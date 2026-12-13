use super::*;
use crate::runtime_host::user_message_tests::test_host;
use chatcmd_runtime::OperationContext;
use serde_json::Value;

pub(super) const GRACE: Duration = Duration::from_secs(120);
pub(super) const OLD_MS: i64 = 3_600_000;

#[test]
fn default_grace_is_safe_for_slow_final_responses() {
    assert_eq!(DEFAULT_FINALIZATION_GRACE_SECONDS, 120);
    const { assert!(DEFAULT_FINALIZATION_GRACE_SECONDS >= MIN_FINALIZATION_GRACE_SECONDS) };
}

pub(super) async fn insert_running_turn(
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

pub(super) async fn insert_running_task_without_turn(
    host: &RuntimeHost,
    agent_id: &str,
    task_id: &str,
    task_updated_at_ms: i64,
) {
    sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,status,generation,created_at_ms,updated_at_ms) VALUES(?,?,?,'Watchdog task without turn','mcp','running',1,?,?)")
        .bind(task_id)
        .bind(agent_id)
        .bind(host.device.id.as_str())
        .bind(task_updated_at_ms)
        .bind(task_updated_at_ms)
        .execute(host.repository.pool())
        .await
        .expect("insert running task without turn");
}

pub(super) async fn insert_live_terminal_session(
    host: &RuntimeHost,
    task_id: &str,
    session_id: &str,
    now: i64,
) {
    sqlx::query("INSERT INTO terminal_sessions(id,task_id,turn_id,executable,working_directory,columns,rows,status,created_at_ms,updated_at_ms) VALUES(?,?,NULL,'cmd.exe','.',80,24,'running',?,?)")
            .bind(session_id)
            .bind(task_id)
            .bind(now)
            .bind(now)
            .execute(host.repository.pool())
            .await
            .expect("insert live terminal session");
    sqlx::query("UPDATE tasks SET active_session_id=? WHERE id=?")
        .bind(session_id)
        .bind(task_id)
        .execute(host.repository.pool())
        .await
        .expect("set active terminal session");
}

pub(super) async fn task_status(host: &RuntimeHost, task_id: &str) -> String {
    sqlx::query_scalar("SELECT status FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read task status")
}

pub(super) async fn status_payloads(host: &RuntimeHost, task_id: &str) -> Vec<Value> {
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
async fn stale_turn_closes_its_running_session_and_clears_active_session() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    let task_id = "task-stale-session";
    let turn_id = "turn-stale-session";
    let session_id = "session-stale-session";
    insert_running_turn(
        &host,
        &agent_id,
        task_id,
        turn_id,
        now - OLD_MS,
        now - OLD_MS,
    )
    .await;
    sqlx::query("UPDATE tasks SET active_session_id=? WHERE id=?")
        .bind(session_id)
        .bind(task_id)
        .execute(host.repository.pool())
        .await
        .expect("set active session");
    sqlx::query("INSERT INTO terminal_sessions(id,task_id,turn_id,executable,working_directory,columns,rows,status,created_at_ms,updated_at_ms) VALUES(?,?,?,'cmd.exe','.',80,24,'exited',?,?)")
        .bind(session_id)
        .bind(task_id)
        .bind(turn_id)
        .bind(now - OLD_MS)
        .bind(now - OLD_MS)
        .execute(host.repository.pool())
        .await
        .expect("insert terminal session");
    sqlx::query("INSERT INTO task_sessions(task_id,session_id,generation,status,created_at_ms,updated_at_ms) VALUES(?,?,1,'running',?,?)")
        .bind(task_id)
        .bind(session_id)
        .bind(now - OLD_MS)
        .bind(now - OLD_MS)
        .execute(host.repository.pool())
        .await
        .expect("insert task session");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    let active_session: Option<String> =
        sqlx::query_scalar("SELECT active_session_id FROM tasks WHERE id=?")
            .bind(task_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read active session");
    assert_eq!(active_session, None);
    let task_session_status: String =
        sqlx::query_scalar("SELECT status FROM task_sessions WHERE task_id=? AND session_id=?")
            .bind(task_id)
            .bind(session_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read task session status");
    assert_eq!(task_session_status, "interrupted");
    let terminal_session_status: String =
        sqlx::query_scalar("SELECT status FROM terminal_sessions WHERE id=?")
            .bind(session_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read terminal session status");
    assert_eq!(terminal_session_status, "exited");
}

#[tokio::test]
async fn live_terminal_prevents_turn_finalization() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_turn(
        &host,
        &agent_id,
        "task-live-turn-terminal",
        "turn-live-terminal",
        now - OLD_MS,
        now - OLD_MS,
    )
    .await;
    insert_live_terminal_session(&host, "task-live-turn-terminal", "terminal-live-turn", now).await;

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(
        task_status(&host, "task-live-turn-terminal").await,
        "running"
    );
    let terminal_status: String =
        sqlx::query_scalar("SELECT status FROM terminal_sessions WHERE id='terminal-live-turn'")
            .fetch_one(host.repository.pool())
            .await
            .expect("read live terminal status");
    assert_eq!(terminal_status, "running");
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

#[tokio::test]
async fn active_browser_request_prevents_turn_interruption() {
    let (host, agent_id, _directory) = test_host().await;
    let now = now_ms();
    insert_running_turn(
        &host,
        &agent_id,
        "task-browser-turn",
        "turn-browser",
        now - OLD_MS,
        now - OLD_MS,
    )
    .await;
    sqlx::query("INSERT INTO chatgpt_bridge_requests(id,task_id,turn_id,agent_id,model,user_content,submitted_content,status,created_at_ms,updated_at_ms) VALUES('browser-turn-request','task-browser-turn','turn-browser',?,'Auto','Hello','Hello','running',?,?)")
        .bind(&agent_id)
        .bind(now - OLD_MS)
        .bind(now - OLD_MS)
        .execute(host.repository.pool())
        .await
        .expect("insert active browser request");

    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog");

    assert_eq!(task_status(&host, "task-browser-turn").await, "running");
    assert!(status_payloads(&host, "task-browser-turn").await.is_empty());

    sqlx::query(
        "UPDATE chatgpt_bridge_requests SET status='completed' WHERE id='browser-turn-request'",
    )
    .execute(host.repository.pool())
    .await
    .expect("complete browser request");
    host.auto_finalize_stale_turns(GRACE)
        .await
        .expect("finalization watchdog after browser end");
    assert_eq!(task_status(&host, "task-browser-turn").await, "interrupted");
}
