//! End-to-end finalizer lifecycle over the real Streamable HTTP MCP transport.
//!
//! These tests use the real `RuntimeHost` behind the real MCP router. They do not
//! use an external OpenCode process, but every tool call goes through JSON-RPC,
//! HTTP identity, the runtime host and SQLite exactly like a local MCP client.

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chatcmd_mcp::{
    AuthProvider, HttpSecurity, McpServer, OriginPolicy, axum_router_with_host_validation,
};
use chatcmd_runtime::{BoxFuture, RuntimeError, RuntimeResult};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{RuntimeHost, user_message_tests::test_host};

const TOKEN: &str = "agent-token";
const CONVERSATION: &str = "finalizer-live-test";

struct FixedAgent(String);

impl AuthProvider for FixedAgent {
    fn authorize<'a>(&'a self, _token: &'a str) -> BoxFuture<'a, RuntimeResult<String>> {
        Box::pin(async move { Ok(self.0.clone()) })
    }
}

struct AllowOrigin;

impl OriginPolicy for AllowOrigin {
    fn authorize<'a>(&'a self, origin: &'a str) -> BoxFuture<'a, RuntimeResult<()>> {
        Box::pin(async move {
            if origin == "https://allowed.example" {
                Ok(())
            } else {
                Err(RuntimeError::new("origin_denied", "origin is not allowed"))
            }
        })
    }
}

fn post(body: impl Into<Body>, session_id: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("/mcp/{TOKEN}"))
        .header("host", "localhost")
        .header("origin", "https://allowed.example")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(session_id) = session_id {
        builder = builder
            .header("mcp-session-id", session_id)
            .header("mcp-protocol-version", "2025-03-26");
    }
    builder.body(body.into()).expect("MCP request")
}

async fn initialize(router: &Router) -> String {
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "finalizer-session-test", "version": "1"}
        }
    })
    .to_string();
    let response = router
        .clone()
        .oneshot(post(initialize, None))
        .await
        .expect("initialize response");
    assert_eq!(response.status(), StatusCode::OK);
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .expect("session header")
        .to_owned();
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string();
    let response = router
        .clone()
        .oneshot(post(initialized, Some(&session)))
        .await
        .expect("initialized response");
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    session
}

async fn call(
    router: &Router,
    session: &str,
    name: &str,
    arguments: Value,
) -> (StatusCode, String) {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
            "_meta": {"openai/session": CONVERSATION}
        }
    })
    .to_string();
    let response = router
        .clone()
        .oneshot(post(body, Some(session)))
        .await
        .expect("tool response");
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("tool body");
    (status, String::from_utf8_lossy(&body).into_owned())
}

fn assert_call_ok((status, body): &(StatusCode, String)) {
    assert_eq!(
        status,
        &StatusCode::OK,
        "MCP tool response was not OK: {body}"
    );
    assert!(
        !body.contains("\"isError\":true"),
        "MCP tool returned an error: {body}"
    );
    assert!(
        !body.contains("\"error\":"),
        "MCP JSON-RPC error instead of a tool result: {body}"
    );
}

async fn router_for(host: &Arc<RuntimeHost>, agent_id: &str) -> Router {
    let security = HttpSecurity::new(
        Arc::new(FixedAgent(agent_id.to_owned())),
        Arc::new(AllowOrigin),
    );
    axum_router_with_host_validation(McpServer::new(host.clone()), security, false)
}

async fn current_turn(host: &RuntimeHost) -> (String, String) {
    let task_id: String = sqlx::query_scalar(
        "SELECT id FROM tasks WHERE status IN ('running','pending','interrupted','completed') ORDER BY created_at_ms DESC,id DESC LIMIT 1",
    )
    .fetch_one(host.repository.pool())
    .await
    .expect("task id");
    let turn_id: String = sqlx::query_scalar(
        "SELECT turn_id FROM timeline_events WHERE task_id=? AND turn_id IS NOT NULL ORDER BY created_at_ms DESC,event_id DESC LIMIT 1",
    )
    .bind(&task_id)
    .fetch_one(host.repository.pool())
    .await
    .expect("turn id");
    (task_id, turn_id)
}

async fn task_status(host: &RuntimeHost, task_id: &str) -> String {
    sqlx::query_scalar("SELECT status FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("task status")
}

async fn completion_contents(host: &RuntimeHost, task_id: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT COALESCE(json_extract(payload_json,'$.content'),'') FROM timeline_events WHERE task_id=? AND kind='status' AND COALESCE(json_extract(payload_json,'$.status'),'')='completed' ORDER BY created_at_ms,event_id",
    )
    .bind(task_id)
    .fetch_all(host.repository.pool())
    .await
    .expect("completion contents")
}

#[tokio::test]
async fn mcp_finalizer_lifecycle_survives_watchdog_interruption_and_late_activity() {
    let (host, agent_id, _directory) = test_host().await;
    let host = Arc::new(host);
    let router = router_for(&host, &agent_id).await;
    let session = initialize(&router).await;

    let result = call(
        &router,
        &session,
        "agent_user_message",
        json!({"content": "please do the work"}),
    )
    .await;
    assert_call_ok(&result);
    let (task_id, turn_id) = current_turn(&host).await;
    assert_eq!(task_status(&host, &task_id).await, "running");

    // Simulate a long model generation: the MCP session is still open, but no
    // durable event arrives for longer than the grace period.
    let old = super::now_ms() - 3_600_000;
    sqlx::query("UPDATE tasks SET updated_at_ms=? WHERE id=?")
        .bind(old)
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("age task");
    sqlx::query("UPDATE timeline_events SET created_at_ms=? WHERE task_id=?")
        .bind(old)
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("age events");
    host.auto_finalize_stale_turns(Duration::from_secs(120))
        .await
        .expect("watchdog");
    assert_eq!(task_status(&host, &task_id).await, "interrupted");
    assert!(completion_contents(&host, &task_id).await.is_empty());

    // Late activity through the same MCP session reopens the task.
    for message in ["still working", "still working again"] {
        let result = call(
            &router,
            &session,
            "agent_progress",
            json!({"taskId": task_id, "turnId": turn_id, "message": message}),
        )
        .await;
        assert_call_ok(&result);
        assert_eq!(task_status(&host, &task_id).await, "running");
        assert!(completion_contents(&host, &task_id).await.is_empty());
    }

    // The real finalizer is still authoritative and produces exactly one response.
    let result = call(
        &router,
        &session,
        "agent_turn_complete",
        json!({"taskId": task_id, "turnId": turn_id, "content": "final answer"}),
    )
    .await;
    assert_call_ok(&result);
    assert_eq!(task_status(&host, &task_id).await, "completed");
    assert_eq!(
        completion_contents(&host, &task_id).await,
        vec!["final answer".to_owned()]
    );
}

#[tokio::test]
async fn mcp_duplicate_finalizer_with_a_new_request_id_keeps_one_completion() {
    let (host, agent_id, _directory) = test_host().await;
    let host = Arc::new(host);
    let router = router_for(&host, &agent_id).await;
    let session = initialize(&router).await;

    let result = call(
        &router,
        &session,
        "agent_user_message",
        json!({"content": "please do the work"}),
    )
    .await;
    assert_call_ok(&result);
    let (task_id, turn_id) = current_turn(&host).await;

    for content in ["first answer", "duplicate answer"] {
        let result = call(
            &router,
            &session,
            "agent_turn_complete",
            json!({"taskId": task_id, "turnId": turn_id, "content": content}),
        )
        .await;
        assert_call_ok(&result);
    }

    assert_eq!(task_status(&host, &task_id).await, "completed");
    // The first persisted finalizer is authoritative; the second requestId is
    // an idempotent duplicate and must not add another final response.
    assert_eq!(
        completion_contents(&host, &task_id).await,
        vec!["first answer".to_owned()]
    );
}

#[tokio::test]
async fn mcp_reconnect_after_interruption_recovers_the_same_turn() {
    let (host, agent_id, _directory) = test_host().await;
    let host = Arc::new(host);
    let router = router_for(&host, &agent_id).await;
    let first_session = initialize(&router).await;

    let result = call(
        &router,
        &first_session,
        "agent_user_message",
        json!({"content": "please do the work"}),
    )
    .await;
    assert_call_ok(&result);
    let (task_id, turn_id) = current_turn(&host).await;

    let old = super::now_ms() - 3_600_000;
    sqlx::query("UPDATE tasks SET updated_at_ms=? WHERE id=?")
        .bind(old)
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("age task");
    sqlx::query("UPDATE timeline_events SET created_at_ms=? WHERE task_id=?")
        .bind(old)
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("age events");
    host.auto_finalize_stale_turns(Duration::from_secs(120))
        .await
        .expect("watchdog");
    assert_eq!(task_status(&host, &task_id).await, "interrupted");

    // A new transport session represents a reconnecting client.
    let second_session = initialize(&router).await;
    let result = call(
        &router,
        &second_session,
        "agent_progress",
        json!({"taskId": task_id, "turnId": turn_id, "message": "reconnected"}),
    )
    .await;
    assert_call_ok(&result);
    assert_eq!(task_status(&host, &task_id).await, "running");

    let result = call(
        &router,
        &second_session,
        "agent_turn_complete",
        json!({"taskId": task_id, "turnId": turn_id, "content": "recovered answer"}),
    )
    .await;
    assert_call_ok(&result);
    assert_eq!(task_status(&host, &task_id).await, "completed");
    assert_eq!(
        completion_contents(&host, &task_id).await,
        vec!["recovered answer".to_owned()]
    );
}

#[tokio::test]
async fn mcp_stopped_task_is_not_reopened_by_a_finalizer_or_the_watchdog() {
    let (host, agent_id, _directory) = test_host().await;
    let host = Arc::new(host);
    let router = router_for(&host, &agent_id).await;
    let session = initialize(&router).await;

    let result = call(
        &router,
        &session,
        "agent_user_message",
        json!({"content": "please do the work"}),
    )
    .await;
    assert_call_ok(&result);
    let (task_id, turn_id) = current_turn(&host).await;
    sqlx::query("UPDATE tasks SET status='stopped',stopped_at_ms=?,updated_at_ms=? WHERE id=?")
        .bind(super::now_ms())
        .bind(super::now_ms() - 3_600_000)
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("stop task");

    let result = call(
        &router,
        &session,
        "agent_turn_complete",
        json!({"taskId": task_id, "turnId": turn_id, "content": "must not be accepted"}),
    )
    .await;
    assert!(
        result.1.contains("stopped") || result.1.contains("isError"),
        "finalizer after stop should be rejected: {}",
        result.1
    );
    host.auto_finalize_stale_turns(Duration::from_secs(120))
        .await
        .expect("watchdog");
    assert_eq!(task_status(&host, &task_id).await, "stopped");
    assert!(completion_contents(&host, &task_id).await.is_empty());
}

#[tokio::test]
async fn mcp_retried_finalizer_with_the_same_request_id_is_idempotent() {
    let (host, agent_id, _directory) = test_host().await;
    let host = Arc::new(host);
    let router = router_for(&host, &agent_id).await;
    let session = initialize(&router).await;

    let result = call(
        &router,
        &session,
        "agent_user_message",
        json!({"content": "please do the work"}),
    )
    .await;
    assert_call_ok(&result);
    let (task_id, turn_id) = current_turn(&host).await;

    for content in ["first answer", "retried answer"] {
        let result = call(
            &router,
            &session,
            "agent_turn_complete",
            json!({
                "taskId": task_id,
                "turnId": turn_id,
                "requestId": "retried-finalizer",
                "content": content
            }),
        )
        .await;
        assert_call_ok(&result);
    }

    assert_eq!(task_status(&host, &task_id).await, "completed");
    assert_eq!(
        completion_contents(&host, &task_id).await,
        vec!["first answer".to_owned()]
    );
}
