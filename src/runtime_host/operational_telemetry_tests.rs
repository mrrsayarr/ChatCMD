use chatcmd_storage::SqliteRepository;
use serde_json::json;
use tempfile::TempDir;

use super::user_message_tests::test_host;
use crate::operational_telemetry::{
    EventQuery, OperationalTelemetryStore, TelemetryRecord, TelemetryRetention, now_ms,
    query_events, query_summary, sanitize_details, sanitize_message,
};

fn tool_record(
    event_id: &str,
    tool: &str,
    outcome: &'static str,
    duration_ms: Option<i64>,
    occurred_at_ms: i64,
) -> TelemetryRecord {
    TelemetryRecord {
        event_id: event_id.to_owned(),
        occurred_at_ms,
        kind: "tool_call",
        severity: if outcome == "success" {
            "info"
        } else {
            "error"
        },
        component: "mcp",
        operation: tool.to_owned(),
        tool_name: Some(tool.to_owned()),
        category: None,
        error_code: None,
        outcome,
        duration_ms,
        task_id: Some("task-test".to_owned()),
        turn_id: Some("turn-test".to_owned()),
        request_id: Some(event_id.to_owned()),
        agent_id: Some("agent-test".to_owned()),
        execution_route: Some("mcp".to_owned()),
        retryable: None,
        message: None,
        details: None,
    }
}

fn diagnostic_record(
    event_id: &str,
    category: &'static str,
    severity: &'static str,
    occurred_at_ms: i64,
) -> TelemetryRecord {
    TelemetryRecord {
        event_id: event_id.to_owned(),
        occurred_at_ms,
        kind: "diagnostic",
        severity,
        component: "runtime",
        operation: "test_operation".to_owned(),
        tool_name: None,
        category: Some(category),
        error_code: Some("test_error".to_owned()),
        outcome: "failure",
        duration_ms: None,
        task_id: Some("task-test".to_owned()),
        turn_id: Some("turn-test".to_owned()),
        request_id: None,
        agent_id: None,
        execution_route: None,
        retryable: Some(false),
        message: Some("bounded diagnostic".to_owned()),
        details: Some(json!({"reason": "test"})),
    }
}

fn event_query(from_ms: i64, to_ms: i64) -> EventQuery<'static> {
    EventQuery {
        from_ms,
        to_ms,
        severity: None,
        component: None,
        category: None,
        tool: None,
        task_id: None,
        search: None,
        limit: 50,
        offset: 0,
    }
}

#[tokio::test]
async fn fresh_database_has_the_telemetry_schema() {
    let (host, _agent_id, _directory) = test_host().await;
    let exists: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='telemetry_events')",
    )
    .fetch_one(host.repository.pool())
    .await
    .expect("schema lookup");
    assert_eq!(exists, 1);
}

#[tokio::test]
async fn writer_persists_tool_and_diagnostic_events() {
    let (host, _agent_id, _directory) = test_host().await;
    let writer = host
        .start_operational_telemetry()
        .expect("telemetry writer");
    let now = now_ms();
    host.telemetry_store.record(tool_record(
        "tool-1",
        "fs_read_text",
        "success",
        Some(12),
        now,
    ));
    host.telemetry_store.record(diagnostic_record(
        "diag-1",
        "WATCHDOG_INTERRUPTION",
        "warning",
        now,
    ));
    host.telemetry_store.flush().await;

    let (events, total) = query_events(
        host.repository.pool(),
        event_query(now - 1_000, now + 1_000),
    )
    .await
    .expect("query events");
    assert_eq!(total, 2);
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .any(|event| event.tool_name.as_deref() == Some("fs_read_text"))
    );
    assert!(
        events
            .iter()
            .any(|event| event.category.as_deref() == Some("WATCHDOG_INTERRUPTION"))
    );
    writer.abort();
}

#[tokio::test]
async fn duplicate_event_ids_are_ignored() {
    let (host, _agent_id, _directory) = test_host().await;
    let writer = host
        .start_operational_telemetry()
        .expect("telemetry writer");
    let now = now_ms();
    let record = tool_record("same-event", "fs_read_text", "success", Some(5), now);
    host.telemetry_store.record(record.clone());
    host.telemetry_store.record(record);
    host.telemetry_store.flush().await;
    let (events, total) = query_events(
        host.repository.pool(),
        event_query(now - 1_000, now + 1_000),
    )
    .await
    .expect("query events");
    assert_eq!(total, 1);
    assert_eq!(events.len(), 1);
    writer.abort();
}

#[tokio::test]
async fn summary_reports_real_counts_and_gates_percentiles_by_sample_size() {
    let (host, _agent_id, _directory) = test_host().await;
    let writer = host
        .start_operational_telemetry()
        .expect("telemetry writer");
    let now = now_ms();
    for duration in 1..=20 {
        host.telemetry_store.record(tool_record(
            &format!("sample-{duration}"),
            "sample_tool",
            "success",
            Some(duration),
            now,
        ));
    }
    for duration in 1..=19 {
        host.telemetry_store.record(tool_record(
            &format!("small-{duration}"),
            "small_tool",
            "failure",
            Some(duration),
            now,
        ));
    }
    host.telemetry_store.flush().await;

    let summary = query_summary(host.repository.pool(), now - 1_000, now + 1_000)
        .await
        .expect("summary");
    assert_eq!(summary.totals.calls, 39);
    assert_eq!(summary.totals.failure, 19);
    let sample = summary
        .tools
        .iter()
        .find(|tool| tool.tool == "sample_tool")
        .expect("sample tool");
    assert_eq!(sample.samples, 20);
    assert_eq!(sample.p50_ms, Some(10));
    assert_eq!(sample.p95_ms, Some(19));
    let small = summary
        .tools
        .iter()
        .find(|tool| tool.tool == "small_tool")
        .expect("small tool");
    assert_eq!(small.p50_ms, None);
    assert_eq!(small.p95_ms, None);
    assert!((summary.totals.error_rate - 19.0 / 39.0).abs() < f64::EPSILON);
    writer.abort();
}

#[tokio::test]
async fn pagination_is_bounded_and_reports_total() {
    let (host, _agent_id, _directory) = test_host().await;
    let writer = host
        .start_operational_telemetry()
        .expect("telemetry writer");
    let now = now_ms();
    for index in 0..300 {
        host.telemetry_store.record(tool_record(
            &format!("page-{index}"),
            "page_tool",
            "success",
            Some(1),
            now,
        ));
    }
    host.telemetry_store.flush().await;
    let mut query = event_query(now - 1_000, now + 1_000);
    query.limit = 50;
    query.offset = 250;
    let (events, total) = query_events(host.repository.pool(), query)
        .await
        .expect("paged query");
    assert_eq!(total, 300);
    assert_eq!(events.len(), 50);
    writer.abort();
}

#[tokio::test]
async fn retention_removes_old_and_excess_events_only() {
    let (host, _agent_id, _directory) = test_host().await;
    let now = now_ms();
    let old = now - 31 * 24 * 60 * 60 * 1_000;
    for index in 0..10 {
        let record = tool_record(
            &format!("fresh-{index}"),
            "fresh_tool",
            "success",
            Some(1),
            now,
        );
        sqlx::query("INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,outcome) VALUES(?,?,?,?,?,?,?)")
            .bind(&record.event_id)
            .bind(record.occurred_at_ms)
            .bind(record.kind)
            .bind(record.severity)
            .bind(record.component)
            .bind(&record.operation)
            .bind(record.outcome)
            .execute(host.repository.pool())
            .await
            .expect("seed fresh");
    }
    sqlx::query("INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,outcome) VALUES('expired',?, 'diagnostic','warning','runtime','old','failure')")
        .bind(old)
        .execute(host.repository.pool())
        .await
        .expect("seed old");
    let writer = host
        .telemetry_store
        .start_writer(
            host.repository.pool().clone(),
            TelemetryRetention {
                days: 30,
                max_events: 5,
            },
        )
        .expect("writer");
    host.telemetry_store.flush().await;
    let expired: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events WHERE event_id='expired'")
            .fetch_one(host.repository.pool())
            .await
            .expect("expired count");
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events")
        .fetch_one(host.repository.pool())
        .await
        .expect("remaining count");
    assert_eq!(expired, 0);
    assert!(remaining <= 5, "remaining {remaining}");
    writer.abort();
}

#[tokio::test]
async fn invalid_telemetry_fields_are_rejected_by_the_schema() {
    let (host, _agent_id, _directory) = test_host().await;
    let error = sqlx::query(
        "INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,outcome) VALUES('bad',1,'tool_call','bogus','mcp','op','success')",
    )
    .execute(host.repository.pool())
    .await
    .expect_err("invalid severity must fail");
    assert!(error.to_string().to_ascii_lowercase().contains("check"));
}

#[tokio::test]
async fn telemetry_survives_database_reopen() {
    let directory = TempDir::new().expect("temporary directory");
    let path = directory.path().join("telemetry.db");
    let (repository, _) = SqliteRepository::open(&path, 1)
        .await
        .expect("open database");
    let store = OperationalTelemetryStore::new();
    let writer = store
        .start_writer(
            repository.pool().clone(),
            TelemetryRetention {
                days: 30,
                max_events: 1_000,
            },
        )
        .expect("writer");
    store.record(tool_record(
        "restart",
        "fs_read_text",
        "success",
        Some(3),
        now_ms(),
    ));
    store.flush().await;
    writer.abort();
    repository.pool().close().await;

    let (reopened, _) = SqliteRepository::open(&path, 1)
        .await
        .expect("reopen database");
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events")
        .fetch_one(reopened.pool())
        .await
        .expect("count after reopen");
    assert_eq!(count, 1);
}

#[tokio::test]
async fn full_queue_drops_instead_of_blocking_the_caller() {
    let store = OperationalTelemetryStore::new();
    for index in 0..600 {
        store.record(tool_record(
            &format!("overflow-{index}"),
            "fs_read_text",
            "success",
            Some(1),
            now_ms(),
        ));
    }
    assert!(store.dropped() >= 88, "dropped {}", store.dropped());
}

#[tokio::test]
async fn batched_persistence_stays_within_a_generous_latency_budget() {
    let (host, _agent_id, _directory) = test_host().await;
    let writer = host
        .start_operational_telemetry()
        .expect("telemetry writer");
    let now = now_ms();
    let started = std::time::Instant::now();
    for index in 0..400 {
        host.telemetry_store.record(tool_record(
            &format!("perf-{index}"),
            "perf_tool",
            "success",
            Some(1),
            now,
        ));
    }
    host.telemetry_store.flush().await;
    let elapsed = started.elapsed();
    println!("persisted 400 telemetry records in {elapsed:?}");
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "persistence took {elapsed:?}"
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events")
        .fetch_one(host.repository.pool())
        .await
        .expect("persisted count");
    assert_eq!(count, 400);
    writer.abort();
}

#[test]
fn messages_and_details_are_redacted_before_persistence() {
    let message = sanitize_message(
        "Authorization: Bearer abc123 token=supersecret password: hunter2 path C:\\work",
    )
    .expect("sanitized message");
    for secret in ["abc123", "supersecret", "hunter2"] {
        assert!(!message.contains(secret), "{message}");
    }
    assert!(message.contains("C:\\work"));
    let details = sanitize_details(&json!({
        "token": "abc",
        "content": "private file body",
        "reason": "timeout",
        "count": 3
    }))
    .expect("sanitized details");
    assert_eq!(details, json!({"reason": "timeout", "count": 3}));
}

#[tokio::test]
async fn tool_receipt_preserves_resolved_identity_without_raw_transport() {
    let (host, agent, _dir) = test_host().await;
    let _writer = host.start_operational_telemetry().unwrap();
    let mut ctx =
        chatcmd_runtime::OperationContext::new("correlation-sync", &agent, "agent_user_message");
    ctx.mcp_session_id = Some("private-transport-sample".into());
    let accepted = host
        .call_persisted(
            "agent_user_message",
            ctx,
            json!({"content":"private-turn-sample"}),
        )
        .await
        .unwrap();
    host.telemetry_store.flush().await;
    let (task,turn,details):(Option<String>,Option<String>,Option<String>)=sqlx::query_as(
        "SELECT task_id,turn_id,details_json FROM telemetry_events WHERE request_id='correlation-sync' AND kind='tool_call'"
    ).fetch_one(host.repository.pool()).await.unwrap();
    assert_eq!(task.as_deref(), accepted["taskId"].as_str());
    assert_eq!(turn.as_deref(), accepted["turnId"].as_str());
    let details = details.unwrap();
    assert!(!details.contains("private-"));
    let info: serde_json::Value = serde_json::from_str(&details).unwrap();
    assert!(
        info["transportRef"]
            .as_str()
            .unwrap()
            .starts_with("transport-")
    );
    assert_eq!(info["taskProvided"], false);
    assert_eq!(info["turnProvided"], false);
}
