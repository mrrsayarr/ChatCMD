use std::{sync::Arc, time::Duration};

use chatcmd_runtime::{RuntimeError, RuntimeResult};
use serde_json::json;
use sqlx::Row as _;
use tokio::task::JoinHandle;
use tracing::warn;
use uuid::Uuid;

use crate::operational_telemetry::DiagnosticEvent;

use super::{RuntimeHost, now_ms};

const DEFAULT_FINALIZATION_GRACE_SECONDS: u64 = 120;
const MIN_FINALIZATION_GRACE_SECONDS: u64 = 30;
const MAX_FINALIZATION_GRACE_SECONDS: u64 = 3_600;
const WATCHDOG_INTERVAL_SECONDS: u64 = 5;
const STALE_TASK_LIMIT: i64 = 100;

impl RuntimeHost {
    pub(crate) fn start_finalization_watchdog(self: &Arc<Self>) -> JoinHandle<()> {
        let host = Arc::clone(self);
        tokio::spawn(async move {
            let grace = finalization_grace();
            let mut interval =
                tokio::time::interval(Duration::from_secs(WATCHDOG_INTERVAL_SECONDS));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                if let Err(error) = host.auto_finalize_stale_turns(grace).await {
                    warn!(code = %error.code, message = %error.message, "finalization watchdog failed");
                }
            }
        })
    }

    pub(super) async fn auto_finalize_stale_turns(&self, grace: Duration) -> RuntimeResult<()> {
        self.expire_stale_subagents(None).await?;
        let grace_ms = i64::try_from(grace.as_millis()).unwrap_or(i64::MAX);
        let cutoff = now_ms().saturating_sub(grace_ms);
        let mut cursor: Option<(i64, String)> = None;
        loop {
            let cursor_ms = cursor.as_ref().map(|(updated_at_ms, _)| *updated_at_ms);
            let cursor_id = cursor.as_ref().map(|(_, task_id)| task_id.as_str());
            let rows = sqlx::query(
                "SELECT id,active_session_id,updated_at_ms FROM tasks WHERE status='running' AND updated_at_ms<=? AND (? IS NULL OR updated_at_ms>? OR (updated_at_ms=? AND id>?)) ORDER BY updated_at_ms,id LIMIT ?",
            )
            .bind(cutoff)
            .bind(cursor_ms)
            .bind(cursor_ms)
            .bind(cursor_ms)
            .bind(cursor_id)
            .bind(STALE_TASK_LIMIT)
            .fetch_all(self.repository.pool())
            .await
            .map_err(watchdog_storage_error)?;
            if rows.is_empty() {
                break;
            }
            let page_len = rows.len();

            for row in rows {
                let task_id = row.get::<String, _>("id");
                let active_session_id = row.get::<Option<String>, _>("active_session_id");
                let updated_at_ms = row.get::<i64, _>("updated_at_ms");
                cursor = Some((updated_at_ms, task_id.clone()));

                let latest_turn = sqlx::query(
                    "SELECT turn_id,session_id FROM timeline_events WHERE task_id=? AND turn_id IS NOT NULL ORDER BY created_at_ms DESC,event_id DESC LIMIT 1",
                )
                .bind(&task_id)
                .fetch_optional(self.repository.pool())
                .await
                .map_err(watchdog_storage_error)?;
                let last_activity_ms = sqlx::query_scalar::<_, Option<i64>>(
                    "SELECT MAX(created_at_ms) FROM timeline_events WHERE task_id=?",
                )
                .bind(&task_id)
                .fetch_one(self.repository.pool())
                .await
                .map_err(watchdog_storage_error)?;
                if last_activity_ms.is_some_and(|activity_ms| activity_ms > cutoff) {
                    continue;
                }

                let Some(latest_turn) = latest_turn else {
                    if self.activities.has_active_task(&task_id)
                        || self.has_active_subagent_for_task(&task_id).await?
                    {
                        continue;
                    }
                    if self
                        .auto_recover_task_without_turn(
                            &task_id,
                            active_session_id.as_deref(),
                            cutoff,
                        )
                        .await?
                    {
                        warn!(
                            task_id,
                            updated_at_ms,
                            reason = "stale_task_without_turn",
                            "stale task without turn events marked interrupted"
                        );
                        self.record_diagnostic(DiagnosticEvent {
                            event_key: &format!("watchdog-no-turn:{task_id}:{updated_at_ms}"),
                            category: "WATCHDOG_INTERRUPTION",
                            severity: "warning",
                            component: "runtime",
                            operation: "finalization_watchdog",
                            error_code: Some("stale_task_without_turn"),
                            outcome: "interrupted",
                            message: "stale running task without turn events was interrupted",
                            task_id: Some(&task_id),
                            turn_id: None,
                            request_id: None,
                            agent_id: None,
                            execution_route: None,
                            retryable: Some(true),
                            details: Some(json!({
                                "lastActivityMs": last_activity_ms,
                                "graceMs": grace_ms,
                                "finalizerMissing": false
                            })),
                        });
                    }
                    continue;
                };
                let turn_id = latest_turn.get::<String, _>("turn_id");
                if self.activities.has_active_task(&task_id)
                    || self.has_active_subagent_work(&task_id, &turn_id).await?
                    || self.has_live_terminal_session(&task_id).await?
                    || self.has_active_browser_request(&task_id).await?
                {
                    continue;
                }
                let session_id = latest_turn
                    .get::<Option<String>, _>("session_id")
                    .or(active_session_id);
                let last_activity_ms = last_activity_ms.unwrap_or(updated_at_ms);
                if self
                    .auto_finalize_turn(&task_id, &turn_id, session_id.as_deref(), cutoff)
                    .await?
                {
                    let grace_ms = i64::try_from(grace.as_millis()).unwrap_or(i64::MAX);
                    warn!(
                        task_id,
                        turn_id,
                        session_id = session_id.as_deref().unwrap_or("-"),
                        last_activity_ms,
                        grace_ms,
                        reason = "finalizer_timeout",
                        "no finalizer or activity within the grace period; turn marked interrupted, not completed"
                    );
                    self.record_diagnostic(DiagnosticEvent {
                        event_key: &format!("watchdog:{task_id}:{turn_id}:{last_activity_ms}"),
                        category: "WATCHDOG_INTERRUPTION",
                        severity: "warning",
                        component: "runtime",
                        operation: "finalization_watchdog",
                        error_code: Some("finalizer_timeout"),
                        outcome: "interrupted",
                        message: "no finalizer or activity within the grace period; turn marked interrupted",
                        task_id: Some(&task_id),
                        turn_id: Some(&turn_id),
                        request_id: None,
                        agent_id: None,
                        execution_route: None,
                        retryable: Some(true),
                        details: Some(json!({
                            "lastActivityMs": last_activity_ms,
                            "graceMs": grace_ms,
                            "finalizerMissing": true
                        })),
                    });
                }
            }
            if page_len < STALE_TASK_LIMIT as usize {
                break;
            }
        }
        Ok(())
    }

    async fn has_active_subagent_for_task(&self, task_id: &str) -> RuntimeResult<bool> {
        let active = sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM subagent_runs WHERE status IN ('pending','running') AND (parent_task_id=? OR child_task_id=?))",
        )
        .bind(task_id)
        .bind(task_id)
        .fetch_one(self.repository.pool())
        .await
        .map_err(watchdog_storage_error)?;
        Ok(active != 0)
    }

    async fn has_live_terminal_session(&self, task_id: &str) -> RuntimeResult<bool> {
        let active = sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM terminal_sessions WHERE task_id=? AND status IN ('starting','running'))",
        )
        .bind(task_id)
        .fetch_one(self.repository.pool())
        .await
        .map_err(watchdog_storage_error)?;
        Ok(active != 0)
    }

    async fn auto_recover_task_without_turn(
        &self,
        task_id: &str,
        active_session_id: Option<&str>,
        cutoff: i64,
    ) -> RuntimeResult<bool> {
        let now = now_ms();
        let event_id = format!("finalization-watchdog-no-turn-{}", Uuid::new_v4());
        let payload = json!({
            "status": "interrupted",
            "autoRecovered": true,
            "finalizerMissing": false,
            "reason": "stale_task_without_turn"
        });
        let mut tx = self
            .repository
            .pool()
            .begin()
            .await
            .map_err(watchdog_storage_error)?;

        // The activity lock is independent from SQLite. Recheck it after acquiring
        // the transaction so an already admitted call keeps ownership of the task.
        if self.activities.has_active_task(task_id) {
            tx.rollback().await.map_err(watchdog_storage_error)?;
            return Ok(false);
        }

        let updated = sqlx::query(
            "UPDATE tasks SET status='interrupted',active_session_id=NULL,updated_at_ms=? WHERE id=? AND status='running' AND updated_at_ms<=? AND active_session_id IS ? AND NOT EXISTS(SELECT 1 FROM timeline_events WHERE task_id=tasks.id AND created_at_ms>?) AND NOT EXISTS(SELECT 1 FROM timeline_events WHERE task_id=tasks.id AND turn_id IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM approvals WHERE task_id=tasks.id AND state='pending') AND NOT EXISTS(SELECT 1 FROM plan_questions WHERE task_id=tasks.id AND state='pending') AND NOT EXISTS(SELECT 1 FROM subagent_runs WHERE status IN ('pending','running') AND (parent_task_id=tasks.id OR child_task_id=tasks.id)) AND NOT EXISTS(SELECT 1 FROM chatgpt_bridge_requests r LEFT JOIN chatgpt_conversations c ON c.active_request_id=r.id WHERE (r.task_id=tasks.id OR c.task_id=tasks.id) AND r.status IN ('queued','running','stop_requested')) AND NOT EXISTS(SELECT 1 FROM terminal_sessions WHERE task_id=tasks.id AND status IN ('starting','running')) AND (active_session_id IS NULL OR EXISTS(SELECT 1 FROM terminal_sessions WHERE id=tasks.active_session_id AND task_id=tasks.id AND status NOT IN ('starting','running')) OR (source='mcp' AND EXISTS(SELECT 1 FROM task_sessions ts WHERE ts.task_id=tasks.id AND ts.session_id=tasks.active_session_id AND ts.generation=tasks.generation AND ts.status IN ('starting','running') AND ts.updated_at_ms<=?)))",
        )
        .bind(now)
        .bind(task_id)
        .bind(cutoff)
        .bind(active_session_id)
        .bind(cutoff)
        .bind(cutoff)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(watchdog_storage_error)?;
            return Ok(false);
        }

        sqlx::query(
            "UPDATE task_sessions SET status='interrupted',updated_at_ms=? WHERE task_id=? AND status IN ('starting','running')",
        )
        .bind(now)
        .bind(task_id)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        sqlx::query(
            "INSERT INTO timeline_events(event_id,task_id,turn_id,session_id,actor,kind,idempotency_key,payload_json,metadata_json,created_at_ms) VALUES(?,?,NULL,NULL,'assistant','status',?,?,NULL,?)",
        )
        .bind(&event_id)
        .bind(task_id)
        .bind(&event_id)
        .bind(payload.to_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        tx.commit().await.map_err(watchdog_storage_error)?;

        self.publish_event(
            event_id,
            "status",
            Some(task_id.to_owned()),
            None,
            None,
            payload,
        );
        Ok(true)
    }

    /// A browser-backed ChatGPT generation produces no MCP timeline events while
    /// the model is reasoning. Its bridge request is the authoritative sign that
    /// the route is still active, so inactivity must not interrupt it.
    async fn has_active_browser_request(&self, task_id: &str) -> RuntimeResult<bool> {
        let active = sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM chatgpt_bridge_requests r LEFT JOIN chatgpt_conversations c ON c.active_request_id=r.id WHERE (r.task_id=? OR c.task_id=?) AND r.status IN ('queued','running','stop_requested'))",
        )
        .bind(task_id)
        .bind(task_id)
        .fetch_one(self.repository.pool())
        .await
        .map_err(watchdog_storage_error)?;
        Ok(active != 0)
    }

    async fn has_active_subagent_work(&self, task_id: &str, turn_id: &str) -> RuntimeResult<bool> {
        let active = sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM subagent_runs WHERE status IN ('pending','running') AND ((parent_task_id=? AND parent_turn_id=?) OR child_task_id=?))",
        )
        .bind(task_id)
        .bind(turn_id)
        .bind(task_id)
        .fetch_one(self.repository.pool())
        .await
        .map_err(watchdog_storage_error)?;
        Ok(active != 0)
    }

    async fn auto_finalize_turn(
        &self,
        task_id: &str,
        turn_id: &str,
        session_id: Option<&str>,
        cutoff: i64,
    ) -> RuntimeResult<bool> {
        let now = now_ms();
        let event_id = format!("finalization-watchdog-{}", Uuid::new_v4());
        // Inactivity is not completion evidence. Record an interrupted turn with
        // explicit finalizer-missing metadata instead of a success-like completed
        // state. A late agent_turn_complete still wins and completes the turn.
        let payload = json!({
            "tool": "agent_turn_complete",
            "status": "interrupted",
            "autoFinalized": true,
            "finalizerMissing": true,
            "reason": "finalizer_timeout"
        });
        let mut tx = self
            .repository
            .pool()
            .begin()
            .await
            .map_err(watchdog_storage_error)?;
        let updated = sqlx::query(
            "UPDATE tasks SET status='interrupted',active_session_id=NULL,updated_at_ms=? WHERE id=? AND status='running' AND updated_at_ms<=? AND NOT EXISTS(SELECT 1 FROM terminal_sessions WHERE task_id=tasks.id AND status IN ('starting','running'))",
        )
        .bind(now)
        .bind(task_id)
        .bind(cutoff)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(watchdog_storage_error)?;
            return Ok(false);
        }
        sqlx::query(
            "UPDATE task_sessions SET status='interrupted',updated_at_ms=? WHERE task_id=? AND status IN ('starting','running')",
        )
        .bind(now)
        .bind(task_id)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        sqlx::query(
            "INSERT INTO timeline_events(event_id,task_id,turn_id,session_id,actor,kind,idempotency_key,payload_json,metadata_json,created_at_ms) VALUES(?,?,?,?,?,'status',?,?,NULL,?)",
        )
        .bind(&event_id)
        .bind(task_id)
        .bind(turn_id)
        .bind(session_id)
        .bind("assistant")
        .bind(&event_id)
        .bind(payload.to_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(watchdog_storage_error)?;
        tx.commit().await.map_err(watchdog_storage_error)?;

        if let Err(error) = self
            .reconcile_orphaned_tool_calls(task_id, turn_id, session_id, "finalizer_timeout", now)
            .await
        {
            tracing::warn!(
                task_id,
                turn_id,
                error = ?error,
                "failed to reconcile orphaned tool calls after watchdog completion"
            );
        }
        self.publish_event(
            event_id,
            "status",
            Some(task_id.to_owned()),
            session_id.map(str::to_owned),
            Some(turn_id.to_owned()),
            payload,
        );
        Ok(true)
    }
}

fn finalization_grace() -> Duration {
    let seconds = std::env::var("CHATCMD_FINALIZATION_GRACE_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_FINALIZATION_GRACE_SECONDS)
        .clamp(
            MIN_FINALIZATION_GRACE_SECONDS,
            MAX_FINALIZATION_GRACE_SECONDS,
        );
    Duration::from_secs(seconds)
}

fn watchdog_storage_error(_: sqlx::Error) -> RuntimeError {
    RuntimeError::new(
        "storage_error",
        "finalization watchdog storage operation failed",
    )
}

#[cfg(test)]
#[path = "finalization_watchdog_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "finalization_watchdog_no_turn_tests.rs"]
mod no_turn_tests;
