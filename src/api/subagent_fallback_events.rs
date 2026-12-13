use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::Row as _;

use crate::runtime_host::subagent_fallback::browser_subagent_prompt as fallback_submitted_content;
use crate::websocket::{AppEvent, AppState};

const MAX_EXTENSION_FALLBACK_ATTEMPTS: i64 = 3;

pub(super) fn fallback_request_value(row: &sqlx::sqlite::SqliteRow, attempt: i64) -> Value {
    let subagent_id = row.get::<String, _>("id");
    let request = row.get::<String, _>("request");
    let submitted_content = fallback_submitted_content(
        row.get::<Option<String>, _>("agent_name").as_deref(),
        &request,
        &subagent_id,
        row.get::<Option<String>, _>("child_task_id")
            .as_deref()
            .unwrap_or(""),
    );
    json!({
        "subagentId": subagent_id,
        "parentTaskId": row.get::<String, _>("parent_task_id"),
        "parentTurnId": row.get::<String, _>("parent_turn_id"),
        "childTaskId": row.get::<Option<String>, _>("child_task_id"),
        "name": row.get::<String, _>("name"),
        "connectedAppId": crate::runtime_host::subagent_fallback::connected_app_id(
            row.get::<Option<String>, _>("agent_name").as_deref()
        ),
        "agentName": row.get::<Option<String>, _>("agent_name"),
        "projectFolder": row.get::<Option<String>, _>("parent_project_folder"),
        "submittedContent": submitted_content,
        "unclaimedDispatch": row.get::<String, _>("fallback_state") == "requested"
            && row.get::<Option<i64>, _>("last_heartbeat_at_ms").is_none(),
        "attempt": attempt,
        "maxAttempts": MAX_EXTENSION_FALLBACK_ATTEMPTS,
        "conversationId": row.get::<Option<String>, _>("fallback_conversation_id"),
        "conversationUrl": row.get::<Option<String>, _>("fallback_conversation_url")
    })
}

pub(super) fn publish_requested(
    state: &Arc<AppState>,
    row: &sqlx::sqlite::SqliteRow,
    attempt: i64,
) {
    let value = fallback_request_value(row, attempt);
    let mut event = AppEvent::new("subagent.fallback_requested", value);
    event.id = format!(
        "subagent-fallback-retry-{}-{attempt}",
        row.get::<String, _>("id")
    );
    event.task_id = Some(row.get::<String, _>("parent_task_id"));
    event.turn_id = Some(row.get::<String, _>("parent_turn_id"));
    state.publish(event);
}

pub(super) fn publish_terminal(
    state: &Arc<AppState>,
    row: &sqlx::sqlite::SqliteRow,
    child_task_id: &str,
    status: &str,
    error: Option<&str>,
) {
    let mut event = AppEvent::new(
        "subagent.status",
        json!({
            "subagentId": row.get::<String, _>("id"),
            "childTaskId": child_task_id,
            "name": row.get::<String, _>("name"),
            "status": status,
            "error": error
        }),
    );
    event.task_id = Some(row.get::<String, _>("parent_task_id"));
    event.session_id = Some(child_task_id.to_owned());
    event.turn_id = Some(row.get::<String, _>("parent_turn_id"));
    state.publish(event);
}
