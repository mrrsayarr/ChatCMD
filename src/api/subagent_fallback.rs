use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row as _;

use crate::websocket::{AppEvent, AppState};

use super::{Problem, db_problem, not_found, now_ms};

const MAX_EXTENSION_FALLBACK_ATTEMPTS: i64 = 3;
#[path = "subagent_browser_completion.rs"]
mod browser_completion;
#[path = "subagent_fallback_events.rs"]
mod fallback_events;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SubagentFallbackStarted {
    tab_id: Option<u32>,
    attempt: i64,
    conversation_id: Option<String>,
    conversation_url: Option<String>,
    connected_app: Option<String>,
    selected_connected_app: Option<String>,
    selected_app_id: Option<String>,
    submitted: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SubagentFallbackResult {
    attempt: i64,
    status: String,
    assistant_content: Option<String>,
    completion_evidence: Option<browser_completion::BrowserFinalEvidence>,
    error_message: Option<String>,
    conversation_id: Option<String>,
    conversation_url: Option<String>,
}

pub(super) async fn pending_subagent_fallbacks(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Value>>, Problem> {
    if !heartbeat::creation_enabled(&state).await? {
        return Ok(Json(Vec::new()));
    }
    let rows = sqlx::query(
        "SELECT r.id,r.parent_task_id,r.parent_turn_id,r.child_task_id,r.name,r.request,r.fallback_state,r.last_heartbeat_at_ms,r.fallback_attempts,r.fallback_conversation_id,r.fallback_conversation_url,a.name AS agent_name,p.project_folder AS parent_project_folder FROM subagent_runs r LEFT JOIN tasks t ON t.id=r.child_task_id LEFT JOIN mcp_agents a ON a.id=t.agent_id LEFT JOIN tasks p ON p.id=r.parent_task_id WHERE r.status='pending' AND r.fallback_state IN ('requested','started') AND r.fallback_attempts BETWEEN 1 AND ? ORDER BY r.updated_at_ms,r.id",
    )
    .bind(MAX_EXTENSION_FALLBACK_ATTEMPTS)
    .fetch_all(state.repository.pool())
    .await
    .map_err(db_problem)?;
    Ok(Json(
        rows.iter()
            .map(|row| {
                fallback_events::fallback_request_value(row, row.get::<i64, _>("fallback_attempts"))
            })
            .collect(),
    ))
}

pub(super) async fn subagent_fallback_started(
    State(state): State<Arc<AppState>>,
    Path(subagent_id): Path<String>,
    Json(input): Json<SubagentFallbackStarted>,
) -> Result<Json<Value>, Problem> {
    validate_attempt(input.attempt)?;
    let subagent_id = subagent_id.trim();
    let row = fallback_row(&state, subagent_id).await?;
    if row.get::<String, _>("status") == "running" {
        let response =
            browser_completion::record_claimed_identity(&state, subagent_id, &input).await?;
        if response["accepted"] == true {
            super::diagnostics_timeline::record_tab(
                &state,
                subagent_id,
                row.get("child_task_id"),
                input.attempt,
                input.tab_id,
            );
            super::diagnostics_timeline::record_picker_confirmation(
                &state,
                subagent_id,
                row.get::<Option<String>, _>("child_task_id").as_deref(),
                row.get::<Option<String>, _>("agent_name").as_deref(),
                input.attempt,
                input.connected_app.as_deref(),
                input.selected_connected_app.as_deref(),
                input.selected_app_id.as_deref(),
                input.submitted,
            );
        }
        return Ok(Json(response));
    }
    if let Some(response) = reject_if_not_current(&row, input.attempt) {
        return Ok(Json(response));
    }

    let conversation_id = clean_optional(input.conversation_id.as_deref());
    let conversation_url = clean_optional(input.conversation_url.as_deref());
    let now = now_ms();
    let mut tx = state
        .repository
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(db_problem)?;
    let updated = sqlx::query("UPDATE subagent_runs SET fallback_state='started',fallback_error=NULL,fallback_conversation_id=COALESCE(?,fallback_conversation_id),fallback_conversation_url=COALESCE(?,fallback_conversation_url),updated_at_ms=? WHERE id=? AND status='pending' AND fallback_state IN ('requested','started') AND fallback_attempts=?")
        .bind(conversation_id)
        .bind(conversation_url)
        .bind(now)
        .bind(subagent_id)
        .bind(input.attempt)
        .execute(&mut *tx)
        .await
        .map_err(db_problem)?;
    if updated.rows_affected() != 1 {
        tx.rollback().await.map_err(db_problem)?;
        return Ok(Json(state_changed_response(&state, subagent_id).await?));
    }

    let child_task_id = row.get::<Option<String>, _>("child_task_id");
    persist_conversation_identity(
        &mut tx,
        child_task_id.as_deref(),
        conversation_id,
        conversation_url,
        now,
    )
    .await?;

    tx.commit().await.map_err(db_problem)?;
    super::diagnostics_timeline::record_tab(
        &state,
        subagent_id,
        child_task_id.clone(),
        input.attempt,
        input.tab_id,
    );
    super::diagnostics_timeline::record_picker_confirmation(
        &state,
        subagent_id,
        child_task_id.as_deref(),
        row.get::<Option<String>, _>("agent_name").as_deref(),
        input.attempt,
        input.connected_app.as_deref(),
        input.selected_connected_app.as_deref(),
        input.selected_app_id.as_deref(),
        input.submitted,
    );
    let mut event = AppEvent::new(
        "subagent.fallback_started",
        json!({
            "subagentId": subagent_id,
            "childTaskId": child_task_id,
            "attempt": input.attempt,
            "conversationId": conversation_id,
            "conversationUrl": conversation_url
        }),
    );
    event.task_id = Some(row.get::<String, _>("parent_task_id"));
    event.turn_id = Some(row.get::<String, _>("parent_turn_id"));
    state.publish(event);
    Ok(Json(json!({"accepted": true, "attempt": input.attempt})))
}

pub(super) async fn subagent_fallback_result(
    State(state): State<Arc<AppState>>,
    Path(subagent_id): Path<String>,
    Json(input): Json<SubagentFallbackResult>,
) -> Result<Json<Value>, Problem> {
    if !matches!(input.status.as_str(), "completed" | "failed" | "stopped") {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "Invalid fallback result",
            "Fallback status must be completed, failed, or stopped.",
        ));
    }
    validate_attempt(input.attempt)?;
    let subagent_id = subagent_id.trim();
    let row = fallback_row(&state, subagent_id).await?;
    if input.status == "completed"
        && input.completion_evidence.is_some()
        && row.get::<String, _>("status") == "running"
        && row.get::<String, _>("fallback_state") == "claimed"
    {
        return browser_completion::recover_claimed_final(&state, subagent_id, &input)
            .await
            .map(Json);
    }
    if let Some(response) = reject_if_not_current(&row, input.attempt) {
        return Ok(Json(response));
    }

    let child_task_id = row
        .get::<Option<String>, _>("child_task_id")
        .ok_or_else(not_found)?;
    let has_assistant_content = input
        .assistant_content
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    let now = now_ms();
    let conversation_id = clean_optional(input.conversation_id.as_deref());
    let conversation_url = clean_optional(input.conversation_url.as_deref());

    // The observer repeats a settled candidate until acknowledged. Keep this
    // attempt alive while agent_user_message races the first browser callback.
    if input.status == "completed"
        && has_assistant_content
        && input.completion_evidence.is_some()
        && browser_completion::awaiting_sync(
            &state,
            subagent_id,
            &child_task_id,
            input.attempt,
            now,
        )
        .await?
    {
        return Ok(Json(
            json!({"accepted":false,"completed":false,"retryScheduled":false,
            "attempt":input.attempt,"status":"pending","reason":"awaiting_mcp_sync"}),
        ));
    }

    let error = input
        .error_message
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(if input.status == "completed" && has_assistant_content {
            "Browser child returned a response before MCP user-message synchronization."
        } else if input.status == "completed" {
            "ChatGPT finished without a usable final response and did not claim MCP."
        } else {
            "ChatGPT extension fallback did not claim MCP."
        });
    let picker_failure = (input.status == "failed")
        .then(|| input.error_message.as_deref().and_then(picker_failure_code))
        .flatten();
    let error = picker_failure.unwrap_or(error);
    let current_attempt = row.get::<i64, _>("fallback_attempts");
    if current_attempt < MAX_EXTENSION_FALLBACK_ATTEMPTS && picker_failure.is_none() {
        let next_attempt = current_attempt + 1;
        let mut tx = state
            .repository
            .pool()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(db_problem)?;
        let updated = sqlx::query("UPDATE subagent_runs SET fallback_state='requested',last_heartbeat_at_ms=NULL,fallback_attempts=?,fallback_error=?,fallback_conversation_id=COALESCE(?,fallback_conversation_id),fallback_conversation_url=COALESCE(?,fallback_conversation_url),updated_at_ms=? WHERE id=? AND status='pending' AND fallback_state IN ('requested','started') AND fallback_attempts=?")
            .bind(next_attempt)
            .bind(error)
            .bind(conversation_id)
            .bind(conversation_url)
            .bind(now)
            .bind(subagent_id)
            .bind(input.attempt)
            .execute(&mut *tx)
            .await
            .map_err(db_problem)?;
        if updated.rows_affected() != 1 {
            tx.rollback().await.map_err(db_problem)?;
            return Ok(Json(state_changed_response(&state, subagent_id).await?));
        }
        persist_conversation_identity(
            &mut tx,
            Some(&child_task_id),
            conversation_id,
            conversation_url,
            now,
        )
        .await?;
        tx.commit().await.map_err(db_problem)?;
        let retry_row = fallback_row(&state, subagent_id).await?;
        fallback_events::publish_requested(&state, &retry_row, next_attempt);
        return Ok(Json(json!({
            "accepted": true,
            "completed": false,
            "retryScheduled": true,
            "attempt": next_attempt,
            "maxAttempts": MAX_EXTENSION_FALLBACK_ATTEMPTS
        })));
    }

    let mut tx = state
        .repository
        .pool()
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(db_problem)?;
    let updated = sqlx::query("UPDATE subagent_runs SET status='failed',fallback_state='exhausted',fallback_error=?,fallback_conversation_id=COALESCE(?,fallback_conversation_id),fallback_conversation_url=COALESCE(?,fallback_conversation_url),updated_at_ms=?,completed_at_ms=? WHERE id=? AND status='pending' AND fallback_state IN ('requested','started') AND fallback_attempts=?")
        .bind(error)
        .bind(conversation_id)
        .bind(conversation_url)
        .bind(now)
        .bind(now)
        .bind(subagent_id)
        .bind(input.attempt)
        .execute(&mut *tx)
        .await
        .map_err(db_problem)?;
    if updated.rows_affected() != 1 {
        tx.rollback().await.map_err(db_problem)?;
        return Ok(Json(state_changed_response(&state, subagent_id).await?));
    }
    persist_conversation_identity(
        &mut tx,
        Some(&child_task_id),
        conversation_id,
        conversation_url,
        now,
    )
    .await?;
    sqlx::query("UPDATE tasks SET status='failed',active_session_id=NULL,updated_at_ms=? WHERE id=? AND status NOT IN ('stopped','completed','failed')")
        .bind(now)
        .bind(&child_task_id)
        .execute(&mut *tx)
        .await
        .map_err(db_problem)?;
    tx.commit().await.map_err(db_problem)?;
    if let Some(code) = picker_failure {
        super::diagnostics_timeline::record_picker_failure(
            &state,
            subagent_id,
            &child_task_id,
            input.attempt,
            code,
        );
    }
    fallback_events::publish_terminal(&state, &row, &child_task_id, "failed", Some(error));
    let mut result = json!({
        "accepted": true,
        "completed": false,
        "retryScheduled": false,
        "exhausted": true
    });
    if let Some(code) = picker_failure {
        result["reason"] = json!("picker_failure");
        result["errorCode"] = json!(code);
    }
    Ok(Json(result))
}

fn picker_failure_code(message: &str) -> Option<&'static str> {
    match message {
        "CHATCMD_APP_NOT_FOUND" => Some("CHATCMD_APP_NOT_FOUND"),
        "CHATCMD_APP_AMBIGUOUS" => Some("CHATCMD_APP_AMBIGUOUS"),
        "CHATCMD_APP_PICKER_UNAVAILABLE" => Some("CHATCMD_APP_PICKER_UNAVAILABLE"),
        "CHATCMD_APP_UNCONFIRMED" => Some("CHATCMD_APP_UNCONFIRMED"),
        "CHATCMD_APP_NOT_CONFIGURED" => Some("CHATCMD_APP_NOT_CONFIGURED"),
        "CHATCMD_APP_BRIDGE_OUTDATED" => Some("CHATCMD_APP_BRIDGE_OUTDATED"),
        _ => None,
    }
}

async fn persist_conversation_identity(
    transaction: &mut sqlx::SqliteConnection,
    child_task_id: Option<&str>,
    conversation_id: Option<&str>,
    conversation_url: Option<&str>,
    now: i64,
) -> Result<(), Problem> {
    let (Some(child_task_id), Some(conversation_id), Some(conversation_url)) =
        (child_task_id, conversation_id, conversation_url)
    else {
        return Ok(());
    };
    super::chatgpt_support::guard_conversation_binding(
        transaction,
        child_task_id,
        Some(conversation_id),
    )
    .await?;
    sqlx::query("INSERT INTO chatgpt_conversations(task_id,conversation_id,conversation_url,model,active_request_id,created_at_ms,updated_at_ms) VALUES(?,?,?,'Auto',NULL,?,?) ON CONFLICT(task_id) DO UPDATE SET conversation_id=excluded.conversation_id,conversation_url=excluded.conversation_url,model=excluded.model,updated_at_ms=excluded.updated_at_ms")
        .bind(child_task_id)
        .bind(conversation_id)
        .bind(conversation_url)
        .bind(now)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(db_problem)?;
    Ok(())
}

async fn fallback_row(
    state: &Arc<AppState>,
    subagent_id: &str,
) -> Result<sqlx::sqlite::SqliteRow, Problem> {
    sqlx::query("SELECT r.id,r.parent_task_id,r.parent_turn_id,r.child_task_id,r.name,r.request,r.status,r.last_heartbeat_at_ms,r.fallback_state,r.fallback_attempts,r.fallback_conversation_id,r.fallback_conversation_url,a.name AS agent_name,p.project_folder AS parent_project_folder FROM subagent_runs r LEFT JOIN tasks t ON t.id=r.child_task_id LEFT JOIN mcp_agents a ON a.id=t.agent_id LEFT JOIN tasks p ON p.id=r.parent_task_id WHERE r.id=? LIMIT 1")
        .bind(subagent_id)
        .fetch_optional(state.repository.pool())
        .await
        .map_err(db_problem)?
        .ok_or_else(not_found)
}

fn validate_attempt(attempt: i64) -> Result<(), Problem> {
    if (1..=MAX_EXTENSION_FALLBACK_ATTEMPTS).contains(&attempt) {
        return Ok(());
    }
    Err(Problem::new(
        StatusCode::BAD_REQUEST,
        "Invalid fallback attempt",
        "Fallback attempt is outside the supported retry range.",
    ))
}

fn reject_if_not_current(row: &sqlx::sqlite::SqliteRow, attempt: i64) -> Option<Value> {
    let current_attempt = row.get::<i64, _>("fallback_attempts");
    let status = row.get::<String, _>("status");
    let fallback_state = row.get::<String, _>("fallback_state");
    if status != "pending" || fallback_state == "claimed" {
        return Some(json!({
            "accepted": false,
            "reason": "already_claimed_or_finished",
            "status": status,
            "fallbackState": fallback_state,
            "attempt": current_attempt
        }));
    }
    if attempt != current_attempt {
        return Some(json!({
            "accepted": false,
            "reason": "stale_attempt",
            "attempt": current_attempt
        }));
    }
    None
}

async fn state_changed_response(
    state: &Arc<AppState>,
    subagent_id: &str,
) -> Result<Value, Problem> {
    let row = fallback_row(state, subagent_id).await?;
    Ok(json!({
        "accepted": false,
        "reason": "already_claimed_or_finished",
        "status": row.get::<String, _>("status"),
        "fallbackState": row.get::<String, _>("fallback_state"),
        "attempt": row.get::<i64, _>("fallback_attempts")
    }))
}

fn clean_optional(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

#[cfg(test)]
#[path = "subagent_fallback_tests.rs"]
mod tests;

#[path = "subagent_fallback_heartbeat.rs"]
mod heartbeat;
pub(super) use heartbeat::subagent_fallback_heartbeat;
