use serde_json::json;
use sqlx::Row as _;

use super::user_message_tests::{test_host, turn_context};
use super::*;

async fn task_count(host: &super::RuntimeHost) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
        .fetch_one(host.repository.pool())
        .await
        .expect("count tasks")
}

#[tokio::test]
async fn chatgpt_bridge_claims_first_tool_call_before_user_message_sync() {
    let (host, agent_id, _directory) = test_host().await;
    let task_id = "task-chatgpt-bridge-pre-user-tool";
    let request_id = "chatgpt-request-pre-user-tool";
    let submitted = "Sử dụng plugin @User message sync test để thực hiện yêu cầu sau:\n\nKiểm tra tool đến trước user message";
    let now = now_ms();

    sqlx::query(
        "INSERT INTO tasks(id,agent_id,device_id,conversation_scope_hash,title,source,status,active_session_id,generation,stopped_at_ms,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,'chatgpt_web','running',NULL,1,NULL,?,?)",
    )
    .bind(task_id)
    .bind(&agent_id)
    .bind(host.device.id.as_str())
    .bind("openai:WEB:temporary-browser-scope")
    .bind("Tool trước user message")
    .bind(now)
    .bind(now)
    .execute(host.repository.pool())
    .await
    .expect("insert bridge task");

    sqlx::query(
        "INSERT INTO chatgpt_bridge_requests(id,task_id,turn_id,agent_id,model,user_content,submitted_content,status,conversation_id,conversation_url,assistant_content,error_message,created_at_ms,updated_at_ms,completed_at_ms) VALUES(?,?,?,?,?,?,?,'running',?,?,NULL,NULL,?,?,NULL)",
    )
    .bind(request_id)
    .bind(task_id)
    .bind("chatgpt-turn-pre-user-tool")
    .bind(&agent_id)
    .bind("Auto")
    .bind("Kiểm tra tool đến trước user message")
    .bind(submitted)
    .bind("WEB:temporary-browser-id")
    .bind("https://chatgpt.com/c/WEB:temporary-browser-id")
    .bind(now)
    .bind(now)
    .execute(host.repository.pool())
    .await
    .expect("insert active bridge request");

    let mut context = turn_context(
        "pre-user-tool-call",
        &agent_id,
        "workspace_roots",
        "turn-from-openai-session",
        "openai:host-session-scope",
    );
    let error = host
        .ensure_call_identity(&mut context, None)
        .await
        .expect_err("tool call before message synchronization must fail closed");
    assert_eq!(error.code, "conversation_identity_unbound");
    assert_eq!(context.task_id, None);
    let request_task: Option<String> =
        sqlx::query_scalar("SELECT task_id FROM chatgpt_bridge_requests WHERE id=?")
            .bind(request_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read bridge request after rejection");
    assert_eq!(request_task.as_deref(), Some(task_id));

    let accepted = host
        .call_persisted(
            "agent_user_message",
            turn_context(
                "sync-pre-user-bridge",
                &agent_id,
                "agent_user_message",
                "chatgpt-turn-pre-user-tool",
                "openai:host-session-scope",
            ),
            json!({"content":submitted}),
        )
        .await
        .expect("current routed user message should bind the active task");
    assert_eq!(accepted["taskId"], task_id);
    let mut continuation = turn_context(
        "post-sync-tool-call",
        &agent_id,
        "workspace_roots",
        "chatgpt-turn-pre-user-tool",
        "openai:host-session-scope",
    );
    continuation.task_id = Some(task_id.to_owned());
    host.ensure_call_identity(&mut continuation, None)
        .await
        .expect("the synchronized route must remain reusable");
    assert_eq!(continuation.task_id.as_deref(), Some(task_id));
    let row = sqlx::query("SELECT source,conversation_scope_hash FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read reused bridge task");
    assert_eq!(row.get::<String, _>("source"), "chatgpt_web");
    assert_eq!(
        row.get::<String, _>("conversation_scope_hash"),
        "openai:WEB:temporary-browser-scope"
    );
    let task_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE agent_id=?")
        .bind(&agent_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("count tasks");
    assert_eq!(
        task_count, 1,
        "pre-user tool call must not create a ghost approval task"
    );
}

#[tokio::test]
async fn chatgpt_bridge_claims_unbound_request_before_bridge_started() {
    let (host, agent_id, _directory) = test_host().await;
    let request_id = "chatgpt-request-unbound-before-started";
    let submitted = "Sử dụng plugin @User message sync test để thực hiện yêu cầu sau:\n\nClaim request trước bridge_started";
    let now = now_ms();

    sqlx::query(
        "INSERT INTO chatgpt_bridge_requests(id,task_id,turn_id,agent_id,model,user_content,submitted_content,status,conversation_id,conversation_url,assistant_content,error_message,created_at_ms,updated_at_ms,completed_at_ms) VALUES(?,NULL,?,?,?,?,?,'queued',NULL,NULL,NULL,NULL,?,?,NULL)",
    )
    .bind(request_id)
    .bind("chatgpt-turn-unbound")
    .bind(&agent_id)
    .bind("Auto")
    .bind("Claim request trước bridge_started")
    .bind(submitted)
    .bind(now)
    .bind(now)
    .execute(host.repository.pool())
    .await
    .expect("insert unbound bridge request");

    let mut context = turn_context(
        "early-tool-before-started",
        &agent_id,
        "workspace_roots",
        "turn-early-tool-before-started",
        "openai:early-host-scope",
    );
    let error = host
        .ensure_call_identity(&mut context, None)
        .await
        .expect_err("tool call before synchronization must not claim a bridge request");
    assert_eq!(error.code, "conversation_identity_unbound");
    assert_eq!(context.task_id, None);
    let request_task: Option<String> =
        sqlx::query_scalar("SELECT task_id FROM chatgpt_bridge_requests WHERE id=?")
            .bind(request_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read claimed request task");
    assert_eq!(request_task, None);
    assert_eq!(task_count(&host).await, 0);

    let accepted = host
        .call_persisted(
            "agent_user_message",
            turn_context(
                "sync-unbound-browser-request",
                &agent_id,
                "agent_user_message",
                "chatgpt-turn-unbound",
                "openai:early-host-scope",
            ),
            json!({"content":submitted}),
        )
        .await
        .expect("exact routed message should claim and synchronize the request");
    let task_id = accepted["taskId"]
        .as_str()
        .expect("claimed task id")
        .to_owned();
    assert_eq!(accepted["turnId"], "chatgpt-turn-unbound");
    let request_task: Option<String> =
        sqlx::query_scalar("SELECT task_id FROM chatgpt_bridge_requests WHERE id=?")
            .bind(request_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read claimed request task");
    assert_eq!(request_task.as_deref(), Some(task_id.as_str()));

    let row =
        sqlx::query("SELECT source,allow_execute,conversation_scope_hash FROM tasks WHERE id=?")
            .bind(&task_id)
            .fetch_one(host.repository.pool())
            .await
            .expect("read claimed task");
    assert_eq!(row.get::<String, _>("source"), "chatgpt_web");
    assert_eq!(row.get::<i64, _>("allow_execute"), 1);
    assert_eq!(
        row.get::<String, _>("conversation_scope_hash"),
        "openai:early-host-scope"
    );

    let task_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE agent_id=?")
        .bind(&agent_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("count claimed tasks");
    assert_eq!(
        task_count, 1,
        "claiming must not create an approval ghost task"
    );
    let mut continuation = turn_context(
        "unbound-request-continuation",
        &agent_id,
        "workspace_roots",
        "chatgpt-turn-unbound",
        "openai:early-host-scope",
    );
    continuation.task_id = Some(task_id);
    host.ensure_call_identity(&mut continuation, None)
        .await
        .expect("the synchronized request remains reusable");
}

#[tokio::test]
async fn long_running_active_chatgpt_bridge_remains_the_unique_tool_identity() {
    let (host, agent_id, _directory) = test_host().await;
    let task_id = "task-chatgpt-long-running-active";
    let request_id = "chatgpt-request-long-running-active";
    let old = now_ms().saturating_sub(5 * 60 * 1000);

    sqlx::query(
        "INSERT INTO tasks(id,agent_id,device_id,conversation_scope_hash,title,source,allow_execute,status,active_session_id,generation,stopped_at_ms,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,'chatgpt_web',1,'running',NULL,1,NULL,?,?)",
    )
    .bind(task_id)
    .bind(&agent_id)
    .bind(host.device.id.as_str())
    .bind("openai:browser-conversation-scope")
    .bind("Long running ChatGPT task")
    .bind(old)
    .bind(old)
    .execute(host.repository.pool())
    .await
    .expect("insert long running task");

    sqlx::query(
        "INSERT INTO chatgpt_bridge_requests(id,task_id,turn_id,agent_id,model,user_content,submitted_content,status,conversation_id,conversation_url,assistant_content,error_message,created_at_ms,updated_at_ms,completed_at_ms) VALUES(?,?,?,?,?,?,?,'running',?,?,NULL,NULL,?,?,NULL)",
    )
    .bind(request_id)
    .bind(task_id)
    .bind("chatgpt-turn-long-running")
    .bind(&agent_id)
    .bind("Auto")
    .bind("Long running")
    .bind("Long running")
    .bind("conversation-long-running")
    .bind("https://chatgpt.com/c/conversation-long-running")
    .bind(old)
    .bind(old)
    .execute(host.repository.pool())
    .await
    .expect("insert long running request");

    sqlx::query(
        "INSERT INTO chatgpt_conversations(task_id,conversation_id,conversation_url,model,active_request_id,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,?,?)",
    )
    .bind(task_id)
    .bind("conversation-long-running")
    .bind("https://chatgpt.com/c/conversation-long-running")
    .bind("Auto")
    .bind(request_id)
    .bind(old)
    .bind(old)
    .execute(host.repository.pool())
    .await
    .expect("insert long running conversation");

    let mut context = turn_context(
        "late-tool-call",
        &agent_id,
        "workspace_roots",
        "turn-from-rotated-openai-session",
        "openai:rotated-host-session-scope",
    );
    let error = host
        .ensure_call_identity(&mut context, None)
        .await
        .expect_err("rotated scope alone must not select an unsynchronized turn");
    assert_eq!(error.code, "conversation_identity_unbound");
    assert_eq!(context.task_id, None);

    let accepted = host
        .call_persisted(
            "agent_user_message",
            turn_context(
                "sync-long-running-turn",
                &agent_id,
                "agent_user_message",
                "chatgpt-turn-long-running",
                "openai:rotated-host-session-scope",
            ),
            json!({"content":"Long running"}),
        )
        .await
        .expect("the exact active request turn can synchronize after reconnect");
    assert_eq!(accepted["taskId"], task_id);
    let mut continuation = turn_context(
        "long-running-continuation",
        &agent_id,
        "workspace_roots",
        "chatgpt-turn-long-running",
        "openai:rotated-host-session-scope",
    );
    continuation.task_id = Some(task_id.to_owned());
    host.ensure_call_identity(&mut continuation, None)
        .await
        .expect("the synchronized task and turn remain reusable");
    assert_eq!(continuation.task_id.as_deref(), Some(task_id));
    let task_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE agent_id=?")
        .bind(&agent_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("count tasks");
    assert_eq!(
        task_count, 1,
        "a rotated OpenAI session must not create a second local task"
    );
}
