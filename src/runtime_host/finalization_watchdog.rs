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
                if let Err(error) = host.expire_stale_subagents(None).await {
                    warn!(code = %error.code, message = %error.message, "sub-agent lease watchdog failed");
                }
                if let Err(error) = host.auto_finalize_stale_turns(grace).await {
                    warn!(code = %error.code, message = %error.message, "finalization watchdog failed");
                }
            }
        })
    }

    pub(super) async fn auto_finalize_stale_turns(&self, grace: Duration) -> RuntimeResult<()> {
        let grace_ms = i64::try_from(grace.as_millis()).unwrap_or(i64::MAX);
        let cutoff = now_ms().saturating_sub(grace_ms);
        let rows = sqlx::query(
            "SELECT id,active_session_id,updated_at_ms FROM tasks WHERE status='running' AND updated_at_ms<=? ORDER BY updated_at_ms,id LIMIT ?",
        )
        .bind(cutoff)
        .bind(STALE_TASK_LIMIT)
        .fetch_all(self.repository.pool())
        .await
        .map_err(watchdog_storage_error)?;

        for row in rows {
            let task_id = row.get::<String, _>("id");
            let active_session_id = row.get::<Option<String>, _>("active_session_id");
            let Some(latest) = sqlx::query(
                "SELECT turn_id,session_id,created_at_ms FROM timeline_events WHERE task_id=? AND turn_id IS NOT NULL ORDER BY created_at_ms DESC,event_id DESC LIMIT 1",
            )
            .bind(&task_id)
            .fetch_optional(self.repository.pool())
            .await
            .map_err(watchdog_storage_error)?
            else {
                continue;
            };
            let Some(turn_id) = latest.get::<Option<String>, _>("turn_id") else {
                continue;
            };
            if latest.get::<i64, _>("created_at_ms") > cutoff
                || self.activities.has_active_turn(&task_id, &turn_id)
                || self.has_active_subagent_work(&task_id, &turn_id).await?
            {
                continue;
            }
            let session_id = latest
                .get::<Option<String>, _>("session_id")
                .or_else(|| active_session_id.clone());
            let last_activity_ms = latest.get::<i64, _>("created_at_ms");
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
        Ok(())
    }

    async fn has_active_subagent_work(&self, task_id: &str, turn_id: &str) -> RuntimeResult<bool> {
        self.expire_stale_subagents(None).await?;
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
            "UPDATE tasks SET status='interrupted',updated_at_ms=? WHERE id=? AND status='running' AND updated_at_ms<=?",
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
mod tests {
    use super::*;
    use crate::runtime_host::user_message_tests::test_host;
    use chatcmd_runtime::OperationContext;
    use serde_json::Value;

    const GRACE: Duration = Duration::from_secs(120);
    const OLD_MS: i64 = 3_600_000;

    #[test]
    fn default_grace_is_safe_for_slow_final_responses() {
        assert_eq!(DEFAULT_FINALIZATION_GRACE_SECONDS, 120);
        const { assert!(DEFAULT_FINALIZATION_GRACE_SECONDS >= MIN_FINALIZATION_GRACE_SECONDS) };
    }

    async fn insert_running_turn(
        host: &RuntimeHost,
        agent_id: &str,
        task_id: &str,
        turn_id: &str,
        task_updated_at_ms: i64,
        event_at_ms: i64,
    ) {
        sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,status,generation,created_at_ms,updated_at_ms) VALUES(?,?,?,'Watchdog task','mcp','running',1,?,?)")
            .bind(task_id)
            .bind(agent_id)
            .bind(host.device.id.as_str())
            .bind(task_updated_at_ms)
            .bind(task_updated_at_ms)
            .execute(host.repository.pool())
            .await
            .expect("insert running task");
        sqlx::query("INSERT INTO timeline_events(event_id,task_id,turn_id,session_id,actor,kind,idempotency_key,payload_json,metadata_json,created_at_ms) VALUES(?,?,?,NULL,'user','message',?,?,NULL,?)")
            .bind(format!("user-{turn_id}"))
            .bind(task_id)
            .bind(turn_id)
            .bind(format!("user-{turn_id}"))
            .bind(json!({"role":"user","content":"do the work"}).to_string())
            .bind(event_at_ms)
            .execute(host.repository.pool())
            .await
            .expect("insert user message event");
    }

    async fn task_status(host: &RuntimeHost, task_id: &str) -> String {
        sqlx::query_scalar("SELECT status FROM tasks WHERE id=?")
            .bind(task_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read task status")
    }

    async fn status_payloads(host: &RuntimeHost, task_id: &str) -> Vec<Value> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT payload_json FROM timeline_events WHERE task_id=? AND kind='status' ORDER BY created_at_ms,event_id",
        )
        .bind(task_id)
        .fetch_all(host.repository.pool())
        .await
        .expect("read status payloads");
        rows.iter()
            .map(|row| serde_json::from_str(row).expect("status payload json"))
            .collect()
    }

    #[tokio::test]
    async fn stale_turn_is_interrupted_with_finalizer_missing_metadata() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-stale",
            "turn-stale",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");

        assert_eq!(task_status(&host, "task-stale").await, "interrupted");
        let payloads = status_payloads(&host, "task-stale").await;
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["status"], "interrupted");
        assert_eq!(payloads[0]["autoFinalized"], true);
        assert_eq!(payloads[0]["finalizerMissing"], true);
        assert_eq!(payloads[0]["reason"], "finalizer_timeout");
    }

    #[tokio::test]
    async fn recent_timeline_activity_prevents_auto_finalization() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-recent",
            "turn-recent",
            now - OLD_MS,
            now,
        )
        .await;

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");

        assert_eq!(task_status(&host, "task-recent").await, "running");
        assert!(status_payloads(&host, "task-recent").await.is_empty());
    }

    #[tokio::test]
    async fn in_flight_tool_prevents_auto_finalization() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-tool",
            "turn-tool",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;
        let mut context = OperationContext::new("request-tool", &agent_id, "fs_read_text");
        context.task_id = Some("task-tool".to_owned());
        context.turn_id = Some("turn-tool".to_owned());
        let _activity = host
            .activities
            .register(&context, "fs_read_text", &json!({}))
            .expect("activity guard");

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");

        assert_eq!(task_status(&host, "task-tool").await, "running");
        assert!(status_payloads(&host, "task-tool").await.is_empty());
    }

    #[tokio::test]
    async fn active_subagent_prevents_parent_auto_finalization() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-parent",
            "turn-parent",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;
        sqlx::query("INSERT INTO subagent_runs(id,parent_task_id,parent_turn_id,child_task_id,name,request,status,created_at_ms,updated_at_ms,worker_id,attempt,lease_expires_at_ms,max_runtime_ms,started_at_ms) VALUES('run-active','task-parent','turn-parent',NULL,'child','read','running',?,?,?,1,?,1800000,?)")
            .bind(now)
            .bind(now)
            .bind(host.subagent_worker_id.as_ref())
            .bind(now + 600_000)
            .bind(now)
            .execute(host.repository.pool())
            .await
            .expect("insert active subagent");

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");

        assert_eq!(task_status(&host, "task-parent").await, "running");
        assert!(status_payloads(&host, "task-parent").await.is_empty());
    }

    #[tokio::test]
    async fn auto_finalization_is_idempotent() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-idempotent",
            "turn-idempotent",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("first watchdog pass");
        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("second watchdog pass");

        assert_eq!(task_status(&host, "task-idempotent").await, "interrupted");
        assert_eq!(status_payloads(&host, "task-idempotent").await.len(), 1);
    }

    #[tokio::test]
    async fn completed_task_is_not_reprocessed() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-done",
            "turn-done",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;
        sqlx::query("UPDATE tasks SET status='completed' WHERE id='task-done'")
            .execute(host.repository.pool())
            .await
            .expect("mark task completed");

        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");

        assert_eq!(task_status(&host, "task-done").await, "completed");
        assert!(status_payloads(&host, "task-done").await.is_empty());
    }

    #[tokio::test]
    async fn concurrent_finalizer_and_watchdog_leave_one_completion() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-race",
            "turn-race",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;
        let mut context = OperationContext::new("request-race", &agent_id, "agent_turn_complete");
        context.task_id = Some("task-race".to_owned());
        context.turn_id = Some("turn-race".to_owned());
        context.mcp_session_id = Some("session-race".to_owned());

        let (watchdog, finalizer) = tokio::join!(
            host.auto_finalize_stale_turns(GRACE),
            host.save_agent_event(&context, "completed", "race answer", None)
        );
        watchdog.expect("watchdog pass");
        finalizer.expect("finalizer");

        assert_eq!(task_status(&host, "task-race").await, "completed");
        let payloads = status_payloads(&host, "task-race").await;
        let completions = payloads
            .iter()
            .filter(|payload| {
                payload["tool"] == "agent_turn_complete" && payload["status"] == "completed"
            })
            .count();
        assert_eq!(completions, 1, "payloads: {payloads:?}");
        assert!(
            payloads
                .iter()
                .any(|payload| payload["content"] == "race answer")
        );
        assert!(
            payloads
                .iter()
                .filter(|payload| payload["autoFinalized"] == true)
                .count()
                <= 1
        );
    }

    #[tokio::test]
    async fn late_finalizer_after_auto_finalization_completes_the_turn() {
        let (host, agent_id, _directory) = test_host().await;
        let now = now_ms();
        insert_running_turn(
            &host,
            &agent_id,
            "task-late",
            "turn-late",
            now - OLD_MS,
            now - OLD_MS,
        )
        .await;
        host.auto_finalize_stale_turns(GRACE)
            .await
            .expect("finalization watchdog");
        assert_eq!(task_status(&host, "task-late").await, "interrupted");

        let mut context = OperationContext::new("request-final", &agent_id, "agent_turn_complete");
        context.task_id = Some("task-late".to_owned());
        context.turn_id = Some("turn-late".to_owned());
        context.mcp_session_id = Some("session-late".to_owned());
        host.save_agent_event(&context, "completed", "final answer", None)
            .await
            .expect("late finalizer");

        assert_eq!(task_status(&host, "task-late").await, "completed");
        let payloads = status_payloads(&host, "task-late").await;
        assert_eq!(payloads.len(), 2);
        assert_eq!(payloads[1]["status"], "completed");
        assert_eq!(payloads[1]["content"], "final answer");
    }
}
