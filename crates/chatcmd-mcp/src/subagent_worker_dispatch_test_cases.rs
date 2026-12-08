#[tokio::test]
async fn sampling_start_returns_while_child_worker_is_still_running() {
    use rmcp::{ServiceExt as _, model::CallToolRequestParams};
    use std::time::Duration;

    let runtime = FakeRuntime::default();
    let recorded = runtime.calls.clone();
    let server_runtime: std::sync::Arc<dyn crate::RuntimeApi> = std::sync::Arc::new(runtime);
    let (server_transport, client_transport) = tokio::io::duplex(32 * 1024);
    let server = crate::McpServer::new(server_runtime);
    let server_handle = tokio::spawn(async move {
        server
            .serve(server_transport)
            .await
            .expect("serve server")
            .waiting()
            .await
            .expect("wait server");
    });
    let handler = BlockingSamplingClient::default();
    let started = handler.started.clone();
    let release = handler.release.clone();
    let client = handler.serve(client_transport).await.expect("serve client");

    let result = tokio::time::timeout(
        Duration::from_millis(500),
        client.peer().call_tool(
            CallToolRequestParams::new("agent_subagent_start").with_arguments(
                json!({
                    "agentId": "agent-test",
                    "taskId": "task-parent",
                    "turnId": "turn-parent",
                    "name": "Background Reader",
                    "request": "Read background.rs"
                })
                .as_object()
                .expect("arguments")
                .clone(),
            ),
        ),
    )
    .await
    .expect("start must return before background child completes")
    .expect("subagent tool call");
    assert!(!result.is_error.unwrap_or(false));
    let structured = result.structured_content.expect("structured result");
    assert_eq!(structured.get("dispatchMode"), Some(&json!("samplingText")));
    assert_eq!(structured.get("dispatchRoute"), Some(&json!("samplingText")));
    assert_eq!(structured.get("requestedModel"), Some(&Value::Null));
    assert_eq!(structured.get("effectiveModel"), Some(&Value::Null));
    assert_eq!(structured.get("effectiveModelVerified"), Some(&json!(false)));
    assert_eq!(structured.get("status"), Some(&json!("running")));
    assert_eq!(structured.get("workerStarted"), Some(&json!(true)));

    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .expect("background model request started");
    {
        let calls = recorded.lock().expect("recorded");
        assert!(
            calls
                .iter()
                .any(|(name, _, _)| name == "agent_user_message")
        );
        assert!(
            !calls
                .iter()
                .any(|(name, _, _)| name == "agent_turn_complete")
        );
        let route_record = calls
            .iter()
            .find(|(name, _, _)| name == "record_subagent_dispatch")
            .expect("route persisted before the worker blocks");
        assert_eq!(route_record.2.get("dispatchRoute"), Some(&json!("samplingText")));
        assert_eq!(route_record.2.get("effectiveModelVerified"), Some(&json!(false)));
    }

    release.notify_one();
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if recorded
                .lock()
                .expect("recorded")
                .iter()
                .any(|(name, _, _)| name == "agent_turn_complete")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("background child completes after release");

    client.cancel().await.expect("cancel client");
    server_handle.await.expect("server task");
}

#[test]
fn requested_model_and_route_never_prove_an_effective_model() {
    use super::{dispatch_response, requested_model};

    assert_eq!(requested_model(&json!({ "requestedModel": " requested " })).as_deref(), Some("requested"));
    assert_eq!(requested_model(&json!({ "model": "picker-label" })).as_deref(), Some("picker-label"));
    assert_eq!(requested_model(&json!({ "requestedModel": "  " })), None);
    let response = dispatch_response(
        json!({ "subagentId": "subagent-test" }),
        &Some("requested".to_owned()),
        "samplingText",
        json!({ "status": "running" }),
    );
    assert_eq!(response.get("requestedModel"), Some(&json!("requested")));
    assert_eq!(response.get("dispatchRoute"), Some(&json!("samplingText")));
    assert_eq!(response.get("dispatchMode"), Some(&json!("samplingText")));
    assert_eq!(response.get("effectiveModel"), Some(&Value::Null));
    assert_eq!(response.get("effectiveModelVerified"), Some(&json!(false)));
}

#[test]
fn verified_model_requires_consistent_nonempty_host_report() {
    use super::note_sampled_model;

    // The worker converts this slot with `.filter(|model| !model.is_empty())` on return.
    let verified = |slot: &Option<String>| slot.clone().filter(|model| !model.is_empty());
    let mut slot: Option<String> = None;
    note_sampled_model(&mut slot, "   ");
    assert_eq!(verified(&slot), None, "empty host report stays unknown");
    note_sampled_model(&mut slot, " host-model ");
    note_sampled_model(&mut slot, "host-model");
    assert_eq!(verified(&slot).as_deref(), Some("host-model"));
    note_sampled_model(&mut slot, "other-model");
    assert_eq!(verified(&slot), None, "conflicting host reports stay unknown");
}
