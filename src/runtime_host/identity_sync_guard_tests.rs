use chatcmd_runtime::OperationContext;
use serde_json::json;

use crate::runtime_host::user_message_tests::{test_host, turn_context};

async fn task_count(host: &super::RuntimeHost) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM tasks")
        .fetch_one(host.repository.pool())
        .await
        .expect("count tasks")
}

#[tokio::test]
async fn same_mcp_session_without_turn_context_does_not_create_phantom_task() {
    let (host, agent, _directory) = test_host().await;
    let mut first = OperationContext::new("sync-user-request", &agent, "agent_user_message");
    first.mcp_session_id = Some("transport-session-a".to_owned());
    let accepted = host
        .call_persisted(
            "agent_user_message",
            first,
            json!({"content":"Read one file"}),
        )
        .await
        .expect("first user message is accepted");
    assert_eq!(task_count(&host).await, 1);

    let mut followup =
        OperationContext::new("list-request-without-correlation", &agent, "agent_progress");
    followup.mcp_session_id = Some("transport-session-a".to_owned());
    let error = host
        .call_persisted("agent_progress", followup, json!({"message":"Reading"}))
        .await
        .expect_err("transport session alone must not select a synchronized turn");

    assert_eq!(error.code, "user_message_sync_required");
    assert_eq!(task_count(&host).await, 1);
    let accepted_task = accepted["taskId"].as_str().expect("task ID");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM timeline_events WHERE task_id=? AND actor='user' AND kind='message'")
            .bind(accepted_task)
            .fetch_one(host.repository.pool())
            .await
            .expect("count synchronized messages"),
        1
    );
}

#[tokio::test]
async fn wrong_turn_is_rejected_before_task_state_changes() {
    let (host, agent, _directory) = test_host().await;
    let accepted = host
        .call_persisted(
            "agent_user_message",
            turn_context(
                "sync-user-for-wrong-turn",
                &agent,
                "agent_user_message",
                "accepted-turn",
                "transport-scope",
            ),
            json!({"content":"Read one file"}),
        )
        .await
        .expect("first user message is accepted");
    let task_id = accepted["taskId"].as_str().expect("task ID").to_owned();
    sqlx::query("UPDATE tasks SET status='completed' WHERE id=?")
        .bind(&task_id)
        .execute(host.repository.pool())
        .await
        .expect("mark task completed before invalid call");

    let mut wrong_turn = OperationContext::new("wrong-turn-request", &agent, "agent_progress");
    wrong_turn.task_id = Some(task_id.clone());
    wrong_turn.turn_id = Some("unrelated-turn".to_owned());
    wrong_turn.mcp_session_id = Some("reconnected-transport-session".to_owned());
    let error = host
        .call_persisted("agent_progress", wrong_turn, json!({"message":"Reading"}))
        .await
        .expect_err("a different turn must not be accepted");

    assert_eq!(error.code, "user_message_sync_required");
    let status: String = sqlx::query_scalar("SELECT status FROM tasks WHERE id=?")
        .bind(task_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read task status");
    assert_eq!(status, "completed");
}
