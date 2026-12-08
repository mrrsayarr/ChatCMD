use super::*;

async fn stored_dispatch_facts(host: &RuntimeHost, subagent_id: &str) -> Value {
    let event_id = chatcmd_storage::subagent_dispatch::event_id(subagent_id);
    let row = sqlx::query("SELECT payload_json FROM timeline_events WHERE event_id=? LIMIT 1")
        .bind(event_id)
        .fetch_one(host.repository.pool())
        .await
        .expect("read stored dispatch facts");
    let raw = row.get::<String, _>("payload_json");
    serde_json::from_str(&raw).expect("stored dispatch facts are JSON")
}

#[tokio::test]
async fn concurrent_late_updates_retain_verified_model_first_hint_and_browser_unknown() {
    let (host, parent, registration, _id, _directory) = fallback_fixture().await;
    let child = registration["childTaskId"]
        .as_str()
        .expect("child task id")
        .to_owned();
    host.record_subagent_dispatch_facts(
        &child,
        &json!({
            "requestedModel": " GPT-First-Hint ",
            "dispatchRoute": "samplingTools",
            "effectiveModel": "GPT-Actual",
            "effectiveModelVerified": true
        }),
    )
    .await
    .expect("seed verified dispatch facts");

    // Late route-only/unverified writers (including a different hint and a
    // picker label) race here; serialized merging must keep the first hint
    // and the verified sampling model regardless of which writer wins.
    let late_facts = vec![
        json!({ "dispatchRoute": "samplingTools" }),
        json!({
            "dispatchRoute": "samplingTools",
            "requestedModel": "GPT-Late-Hint",
            "effectiveModel": "GPT-Picker",
            "effectiveModelVerified": false
        }),
        json!({ "dispatchMode": "samplingTools", "requestedModel": "GPT-Late-Hint" }),
        json!({ "requestedModel": "GPT-Late-Hint" }),
        json!({
            "dispatchRoute": "samplingTools",
            "requestedModel": "  ",
            "effectiveModel": null,
            "effectiveModelVerified": false
        }),
        json!({ "effectiveModel": "GPT-Picker", "effectiveModelVerified": false }),
    ];
    let mut writers = Vec::new();
    for facts in late_facts {
        let host = host.clone();
        let child = child.clone();
        writers.push(tokio::spawn(async move {
            host.record_subagent_dispatch_facts(&child, &facts).await
        }));
    }
    for writer in writers {
        writer
            .await
            .expect("dispatch writer task")
            .expect("record late dispatch facts");
    }

    let stored = stored_dispatch_facts(&host, registration["subagentId"].as_str().unwrap()).await;
    assert_eq!(stored["requestedModel"], "GPT-First-Hint");
    assert_eq!(stored["dispatchRoute"], "samplingTools");
    assert_eq!(stored["effectiveModel"], "GPT-Actual");
    assert_eq!(stored["effectiveModelVerified"], true);

    // The browser route never promotes a picker label, even from a late
    // record claiming verification without restating the route.
    let browser_registration = host
        .register_subagent_with_requested_model(
            &parent,
            "Browser reader",
            "Read the browser source",
            None,
            Some("GPT-First-Hint"),
        )
        .await
        .expect("register browser child");
    let browser_child = browser_registration["childTaskId"]
        .as_str()
        .expect("browser child task id")
        .to_owned();
    host.record_subagent_dispatch_facts(
        &browser_child,
        &json!({
            "dispatchRoute": "extensionFallback",
            "requestedModel": "GPT-Late-Hint",
            "effectiveModel": "GPT-Picker",
            "effectiveModelVerified": true
        }),
    )
    .await
    .expect("record browser dispatch facts");
    host.record_subagent_dispatch_facts(
        &browser_child,
        &json!({ "effectiveModel": "GPT-Picker-2", "effectiveModelVerified": true }),
    )
    .await
    .expect("record late verified browser claim");

    let browser =
        stored_dispatch_facts(&host, browser_registration["subagentId"].as_str().unwrap()).await;
    assert_eq!(browser["requestedModel"], "GPT-First-Hint");
    assert_eq!(browser["dispatchRoute"], "extensionFallback");
    assert_eq!(browser["effectiveModel"], Value::Null);
    assert_eq!(browser["effectiveModelVerified"], false);
}
