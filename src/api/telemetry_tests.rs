use std::sync::Arc;

use axum::extract::{Query, State};

use super::*;
use crate::runtime_host::user_message_tests::test_host;

async fn seed(pool: &sqlx::SqlitePool, now: i64) {
    for index in 1..=20 {
        sqlx::query(
            "INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,tool_name,outcome,duration_ms,task_id,turn_id) VALUES(?,?, 'tool_call','info','mcp','fs_read_text','fs_read_text','success',?, 'task-1','turn-1')",
        )
        .bind(format!("tool-{index}"))
        .bind(now)
        .bind(index)
        .execute(pool)
        .await
        .expect("seed tool event");
    }
    sqlx::query(
        "INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,category,error_code,outcome,message,task_id,turn_id) VALUES('diag-1',?, 'diagnostic','warning','runtime','finalization_watchdog','WATCHDOG_INTERRUPTION','finalizer_timeout','interrupted','no finalizer','task-1','turn-1')",
    )
    .bind(now)
    .execute(pool)
    .await
    .expect("seed diagnostic");
}

#[tokio::test]
async fn summary_and_events_return_persisted_telemetry() {
    let (host, _agent_id, directory) = test_host().await;
    let now = crate::operational_telemetry::now_ms();
    let state = Arc::new(host.test_app_state(directory.path().display().to_string()));
    seed(state.repository.pool(), now).await;

    let Json(summary) = telemetry_summary(
        State(state.clone()),
        Query(RangeQuery {
            from_ms: Some(now - 1_000),
            to_ms: Some(now + 1_000),
        }),
    )
    .await
    .expect("summary response");
    assert_eq!(summary["totals"]["calls"], 20);
    assert_eq!(summary["totals"]["success"], 20);
    assert_eq!(summary["tools"][0]["samples"], 20);
    assert_eq!(summary["tools"][0]["p95Ms"], 19);
    assert_eq!(summary["diagnostics"]["total"], 1);

    let Json(events) = telemetry_events(
        State(state),
        Query(EventsQuery {
            from_ms: Some(now - 1_000),
            to_ms: Some(now + 1_000),
            severity: Some("warning".to_owned()),
            component: None,
            category: None,
            tool: None,
            task_id: None,
            q: None,
            page: Some(1),
            page_size: Some(10),
        }),
    )
    .await
    .expect("events response");
    assert_eq!(events["total"], 1);
    assert_eq!(events["items"][0]["category"], "WATCHDOG_INTERRUPTION");
    assert_eq!(events["items"][0]["taskId"], "task-1");
    assert!(events["items"][0]["occurredAt"].is_string());
    assert_eq!(events["droppedByQueue"], 0);
}

#[tokio::test]
async fn invalid_ranges_are_rejected() {
    let (host, _agent_id, directory) = test_host().await;
    let state = Arc::new(host.test_app_state(directory.path().display().to_string()));
    let error = telemetry_summary(
        State(state),
        Query(RangeQuery {
            from_ms: Some(10),
            to_ms: Some(5),
        }),
    )
    .await
    .expect_err("inverted range");
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
}
