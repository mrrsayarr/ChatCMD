use super::*;
use crate::runtime_host::user_message_tests::test_host;

#[tokio::test]
async fn root_api_includes_nested_approvals_and_stop_cascades_to_grandchildren() {
    let (host, agent, dir) = test_host().await;
    let state = host.test_app_state(dir.path().join("tree.db").display().to_string());
    let now = now_ms();
    for task in ["root", "child", "grandchild"] {
        sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,status,generation,created_at_ms,updated_at_ms) VALUES(?,?,?,?,'mcp','running',1,?,?)")
            .bind(task).bind(&agent).bind(state.device.id.as_str()).bind(task).bind(now).bind(now).execute(state.repository.pool()).await.unwrap();
    }
    for (id, parent, turn, child) in [
        ("subagent-child", "root", "root-turn", "child"),
        ("subagent-grandchild", "child", "child-turn", "grandchild"),
    ] {
        sqlx::query("INSERT INTO subagent_runs(id,parent_task_id,parent_turn_id,child_task_id,name,request,status,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,'Work','running',?,?)")
            .bind(id).bind(parent).bind(turn).bind(child).bind(id).bind(now).bind(now).execute(state.repository.pool()).await.unwrap();
    }
    sqlx::query("INSERT INTO approvals(id,task_id,state,request_json,created_at_ms) VALUES('approval-grandchild','grandchild','pending',?,?)")
        .bind(json!({"tool":"fs_read_text","turnId":"grandchild-turn","input":{"path":"file.rs"}}).to_string()).bind(now).execute(state.repository.pool()).await.unwrap();
    let (parent, runs) = task_subagent_data(&state, "root").await.unwrap();
    assert!(parent.is_none());
    assert_eq!(runs.len(), 2);
    let grandchild = runs.iter().find(|v| v["taskId"] == "grandchild").unwrap();
    assert_eq!(grandchild["rootTurnId"], "root-turn");
    assert_eq!(grandchild["parentTurnId"], "child-turn");
    assert_eq!(grandchild["parentTaskId"], "child");
    let approvals = pending_subagent_approvals(&state, "root").await.unwrap();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["childTaskId"], "grandchild");
    assert_eq!(approvals[0]["rootTurnId"], "root-turn");
    interrupt_active_child_subagents(&state, "root")
        .await
        .unwrap();
    let (_, runs) = task_subagent_data(&state, "root").await.unwrap();
    assert!(runs.iter().all(|r| r["status"] == "interrupted"));
    assert!(
        pending_subagent_approvals(&state, "root")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn root_api_includes_server_dispatch_facts_and_explicit_work_outcome() {
    let (host, agent, dir) = test_host().await;
    let state = host.test_app_state(dir.path().join("dispatch.db").display().to_string());
    let now = now_ms();
    for task in ["root", "child", "browser"] {
        sqlx::query("INSERT INTO tasks(id,agent_id,device_id,title,source,status,generation,created_at_ms,updated_at_ms) VALUES(?,?,?,?,'mcp','completed',1,?,?)")
            .bind(task).bind(&agent).bind(state.device.id.as_str()).bind(task).bind(now - 10_000).bind(now).execute(state.repository.pool()).await.unwrap();
    }
    for (id, child) in [("subagent-child", "child"), ("subagent-browser", "browser")] {
        sqlx::query("INSERT INTO subagent_runs(id,parent_task_id,parent_turn_id,child_task_id,name,request,status,created_at_ms,updated_at_ms,started_at_ms,completed_at_ms) VALUES(?,?,?,?,'Work','read','completed',?,?,?,?)")
            .bind(id).bind("root").bind("root-turn").bind(child).bind(now - 10_000).bind(now).bind(now - 5_000).bind(now - 1_000).execute(state.repository.pool()).await.unwrap();
    }
    // Real server writer: sampling child keeps its verified model; the browser
    // route must drop a picker label even when a caller claims it verified.
    host.record_subagent_dispatch_facts(
        "child",
        &json!({
            "requestedModel": " GPT-Requested ", "dispatchRoute": "samplingTools",
            "effectiveModel": " GPT-Actual ", "effectiveModelVerified": true
        }),
    )
    .await
    .unwrap();
    host.record_subagent_dispatch_facts(
        "browser",
        &json!({
            "requestedModel": "GPT-Requested", "dispatchRoute": "extensionFallback",
            "effectiveModel": "GPT-Picker", "effectiveModelVerified": true
        }),
    )
    .await
    .unwrap();
    // Durable report events for the sampling child: final + agent-declared partial.
    for (event_id, kind, payload, at) in [
        (
            "child-user",
            "message",
            json!({"role": "user", "content": "CMDGPT_SUBAGENT_ID=subagent-child"}),
            now - 4_000,
        ),
        (
            "child-final",
            "status",
            json!({"status": "completed", "tool": "agent_turn_complete", "content": "partial findings"}),
            now - 3_000,
        ),
        (
            "child-quality",
            "status",
            json!({"status": "quality", "finalEventId": "child-final", "qualityReport": {"workOutcome": "partial", "workOutcomeProvenance": "agentDeclared"}}),
            now - 2_000,
        ),
    ] {
        let actor = if event_id == "child-user" {
            "user"
        } else {
            "assistant"
        };
        sqlx::query("INSERT INTO timeline_events(event_id,task_id,turn_id,actor,kind,idempotency_key,payload_json,created_at_ms) VALUES(?,?,?,?,?,?,?,?)")
            .bind(event_id).bind("child").bind("turn-subagent-child").bind(actor).bind(kind).bind(event_id).bind(payload.to_string()).bind(at)
            .execute(state.repository.pool()).await.unwrap();
    }

    let (_, runs) = task_subagent_data(&state, "root").await.unwrap();
    assert_eq!(runs.len(), 2);
    let child = runs.iter().find(|v| v["taskId"] == "child").unwrap();
    assert_eq!(child["requestedModel"], "GPT-Requested");
    assert_eq!(child["dispatchRoute"], "samplingTools");
    assert_eq!(child["dispatchMode"], "samplingTools");
    assert_eq!(child["effectiveModel"], "GPT-Actual");
    assert_eq!(child["effectiveModelVerified"], true);
    assert_eq!(child["status"], "completed");
    assert_eq!(
        child["workOutcome"], "partial",
        "explicit report outcome, not lifecycle"
    );
    assert_eq!(child["workOutcomeProvenance"], "agentDeclared");
    let browser = runs.iter().find(|v| v["taskId"] == "browser").unwrap();
    assert_eq!(browser["dispatchRoute"], "extensionFallback");
    assert_eq!(
        browser["effectiveModel"],
        Value::Null,
        "browser effective model stays unknown"
    );
    assert_eq!(browser["effectiveModelVerified"], false);
    assert_eq!(browser["status"], "completed");
    assert_eq!(
        browser["workOutcome"], "unknown",
        "lifecycle completed without an agent-declared report never masquerades as work outcome"
    );
}
