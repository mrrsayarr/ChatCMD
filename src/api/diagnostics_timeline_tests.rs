use std::sync::Arc;

use axum::extract::{Query, State};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::runtime_host::user_message_tests::test_host;

async fn fixture() -> (Arc<AppState>, TempDir, i64) {
    let (host, agent, dir) = test_host().await;
    let state = Arc::new(host.test_app_state(dir.path().join("timeline.db").display().to_string()));
    let pool = state.repository.pool();
    let now = crate::operational_telemetry::now_ms();
    for id in ["timeline-parent", "timeline-child"] {
        sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,status,generation,created_at_ms,updated_at_ms) VALUES(?,?,?,'private title','mcp','running',1,?,?)")
            .bind(id).bind(&agent).bind(state.device.id.as_str()).bind(now).bind(now).execute(pool).await.unwrap();
    }
    sqlx::query("INSERT INTO subagent_runs(id,parent_task_id,parent_turn_id,child_task_id,name,request,status,created_at_ms,updated_at_ms,worker_id,attempt,started_at_ms) VALUES('timeline-run','timeline-parent','parent-turn','timeline-child','private name','private request','running',?,?, 'worker-a',2,?)")
        .bind(now).bind(now).bind(now).execute(pool).await.unwrap();
    sqlx::query("UPDATE subagent_runs SET fallback_attempts=1")
        .execute(pool)
        .await
        .unwrap();
    (state, dir, now)
}

#[tokio::test]
async fn timeline_returns_safe_correlated_structured_events() {
    let (state, _dir, now) = fixture().await;
    sqlx::query("INSERT INTO timeline_events(event_id,task_id,turn_id,actor,kind,idempotency_key,payload_json,created_at_ms) VALUES('safe-event','timeline-child','child-turn','assistant','tool_call','safe-event',?,?)")
        .bind(json!({"tool":"agent_subagent_wait","requestId":"req-1","status":"started","content":"DO NOT RETURN","arguments":{"secret":"DO NOT RETURN"}}).to_string()).bind(now).execute(state.repository.pool()).await.unwrap();
    let result = diagnostics_timeline(
        State(state),
        Query(TimelineQuery {
            from_ms: Some(now - 1),
            to_ms: Some(now + 1),
            parent_task_id: None,
            child_task_id: None,
            worker_id: None,
            execution_mode: None,
            category: None,
            page: None,
            page_size: None,
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(result["total"], 1);
    assert_eq!(result["items"][0]["subagentId"], "timeline-run");
    assert_eq!(result["items"][0]["executionMode"], "extensionFallback");
    assert_eq!(result["items"][0]["events"][3]["stage"], "tool_started");
    assert_eq!(result["items"][0]["events"][3]["requestId"], "req-1");
    let serialized = result.to_string();
    assert!(!serialized.contains("DO NOT RETURN"));
    assert!(!serialized.contains("private request"));
}

#[tokio::test]
async fn timeline_filters_runs_and_clamps_page_size() {
    let (state, _dir, now) = fixture().await;
    let result = diagnostics_timeline(
        State(state),
        Query(TimelineQuery {
            from_ms: Some(now - 1),
            to_ms: Some(now + 1),
            parent_task_id: Some("other-parent".into()),
            child_task_id: None,
            worker_id: None,
            execution_mode: None,
            category: None,
            page: Some(0),
            page_size: Some(1000),
        }),
    )
    .await
    .unwrap()
    .0;
    assert_eq!(result["total"], 0);
    assert_eq!(result["page"], 1);
    assert_eq!(result["pageSize"], 25);
}
