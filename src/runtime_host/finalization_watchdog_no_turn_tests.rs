use super::{
    now_ms,
    tests::{
        GRACE, OLD_MS, insert_live_terminal_session, insert_running_task_without_turn,
        insert_running_turn, status_payloads, task_status,
    },
};
use crate::runtime_host::user_message_tests::test_host;
use chatcmd_runtime::OperationContext;
use serde_json::{Value, json};

#[tokio::test]
async fn stale_task_without_turn_is_interrupted_without_fabricating_a_turn() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-no-turn", now - OLD_MS).await;

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-no-turn").await, "interrupted");
    let (turn_id, payload): (Option<String>, String) = sqlx::query_as(
        "SELECT turn_id,payload_json FROM timeline_events WHERE task_id=? AND kind='status'",
    )
    .bind("task-no-turn")
    .fetch_one(host.repository.pool())
    .await
    .expect("read no-turn status event");
    assert_eq!(turn_id, None);
    let payload: Value = serde_json::from_str(&payload).expect("status payload json");
    assert_eq!(payload["status"], "interrupted");
    assert_eq!(payload["reason"], "stale_task_without_turn");
    assert_eq!(payload["finalizerMissing"], false);
}

#[tokio::test]
async fn stale_mcp_session_is_recovered_only_with_matching_task_generation() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    let task_id = "task-mcp-session";
    let session_id = "mcp-session-stale";
    insert_running_task_without_turn(&host, &agent_id, task_id, now - OLD_MS).await;
    sqlx::query("UPDATE tasks SET active_session_id=? WHERE id=?")
        .bind(session_id)
        .bind(task_id)
        .execute(host.repository.pool())
        .await
        .expect("set active MCP session");
    sqlx::query("INSERT INTO task_sessions(task_id,session_id,generation,status,created_at_ms,updated_at_ms) VALUES(?,?,1,'running',?,?)")
        .bind(task_id)
        .bind(session_id)
        .bind(now - OLD_MS)
        .bind(now - OLD_MS)
        .execute(host.repository.pool())
        .await
        .expect("insert matching stale MCP session");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, task_id).await, "interrupted");
    let (active_session, session_status): (Option<String>, String) = sqlx::query_as(
        "SELECT t.active_session_id,s.status FROM tasks t JOIN task_sessions s ON s.task_id=t.id WHERE t.id=? AND s.session_id=?",
    )
    .bind(task_id)
    .bind(session_id)
    .fetch_one(host.repository.pool())
    .await
    .expect("read recovered MCP session");
    assert_eq!(active_session, None);
    assert_eq!(session_status, "interrupted");
}

#[tokio::test]
async fn unknown_active_session_ownership_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-unknown-session", now - OLD_MS).await;
    sqlx::query(
        "UPDATE tasks SET active_session_id='foreign-session' WHERE id='task-unknown-session'",
    )
    .execute(host.repository.pool())
    .await
    .expect("set unmatched active session");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-unknown-session").await, "running");
}

#[tokio::test]
async fn active_call_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-active-call", now - OLD_MS).await;
    let mut context = OperationContext::new("active-no-turn", &agent_id, "fs_read_text");
    context.task_id = Some("task-active-call".to_owned());
    context.turn_id = Some("unpersisted-turn".to_owned());
    let _activity = host
        .activities
        .register(&context, "fs_read_text", &json!({}))
        .expect("active call guard");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-active-call").await, "running");
    assert!(status_payloads(&host, "task-active-call").await.is_empty());
}

#[tokio::test]
async fn pending_approval_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-pending-approval", now - OLD_MS).await;
    sqlx::query("INSERT INTO approvals(id,task_id,session_id,state,request_json,created_at_ms) VALUES('approval-pending','task-pending-approval',NULL,'pending','{}',?)")
            .bind(now - OLD_MS)
            .execute(host.repository.pool())
            .await
            .expect("insert pending approval");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-pending-approval").await, "running");
    assert!(
        status_payloads(&host, "task-pending-approval")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn active_browser_request_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-browser-request", now - OLD_MS).await;
    sqlx::query("INSERT INTO chatgpt_bridge_requests(id,task_id,turn_id,agent_id,model,user_content,submitted_content,status,created_at_ms,updated_at_ms) VALUES('browser-request','task-browser-request','browser-turn',?,'Auto','Hello','Hello','running',?,?)")
        .bind(&agent_id)
        .bind(now - OLD_MS)
        .bind(now - OLD_MS)
        .execute(host.repository.pool())
        .await
        .expect("insert active browser request");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-browser-request").await, "running");
}

#[tokio::test]
async fn active_child_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-active-child", now - OLD_MS).await;
    sqlx::query("INSERT INTO subagent_runs(id,parent_task_id,parent_turn_id,child_task_id,name,request,status,created_at_ms,updated_at_ms,worker_id,attempt,lease_expires_at_ms,max_runtime_ms,started_at_ms) VALUES('run-no-turn','task-active-child','unpersisted-turn',NULL,'child','read','running',?,?,?,1,?,1800000,?)")
        .bind(now)
        .bind(now)
        .bind(host.subagent_worker_id.as_ref())
        .bind(now + 600_000)
        .bind(now)
        .execute(host.repository.pool())
        .await
        .expect("insert active child");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-active-child").await, "running");
}

#[tokio::test]
async fn live_terminal_session_prevents_no_turn_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-live-terminal", now - OLD_MS).await;
    insert_live_terminal_session(&host, "task-live-terminal", "terminal-live", now).await;

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-live-terminal").await, "running");
    let session_status: String =
        sqlx::query_scalar("SELECT status FROM terminal_sessions WHERE id='terminal-live'")
            .fetch_one(host.repository.pool())
            .await
            .expect("read terminal status");
    assert_eq!(session_status, "running");
}

#[tokio::test]
async fn newer_no_turn_timeline_activity_prevents_recovery() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_task_without_turn(&host, &agent_id, "task-recent-no-turn", now - OLD_MS).await;
    sqlx::query("INSERT INTO timeline_events(event_id,task_id,turn_id,session_id,actor,kind,idempotency_key,payload_json,created_at_ms) VALUES('recent-no-turn','task-recent-no-turn',NULL,NULL,'system','status','recent-no-turn','{}',?)")
            .bind(now)
            .execute(host.repository.pool())
            .await
            .expect("insert recent timeline activity");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-recent-no-turn").await, "running");
    let statuses = status_payloads(&host, "task-recent-no-turn").await;
    assert_eq!(statuses, vec![json!({})]);
}

#[tokio::test]
async fn keyset_scan_recovers_stale_tasks_past_the_first_hundred() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    let stale_at = now - OLD_MS;
    for index in 0..101 {
        let task_id = format!("task-no-turn-{index:03}");
        insert_running_task_without_turn(&host, &agent_id, &task_id, stale_at).await;
    }
    insert_running_turn(
        &host,
        &agent_id,
        "task-z-turn",
        "turn-z",
        stale_at,
        stale_at,
    )
    .await;

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    let running_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tasks WHERE id LIKE 'task-no-turn-%' AND status='running'",
    )
    .fetch_one(host.repository.pool())
    .await
    .expect("count no-turn running tasks");
    assert_eq!(running_count, 0);
    assert_eq!(task_status(&host, "task-z-turn").await, "interrupted");
}
