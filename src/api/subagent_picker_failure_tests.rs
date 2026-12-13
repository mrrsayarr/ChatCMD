use super::*;

#[tokio::test]
async fn unrecognized_picker_error_text_keeps_existing_retry_behavior() {
    let (state, _directory) = fixture().await;
    let Json(result) = subagent_fallback_result(
        State(state),
        Path(SUBAGENT_ID.to_owned()),
        Json(SubagentFallbackResult {
            completion_evidence: None,
            attempt: 1,
            status: "failed".to_owned(),
            assistant_content: None,
            error_message: Some("CHATCMD_APP_NOT_FOUND: private detail".to_owned()),
            conversation_id: None,
            conversation_url: None,
        }),
    )
    .await
    .expect("unrecognized fallback error");
    assert_eq!(result["retryScheduled"], true);
    assert_eq!(result["attempt"], 2);
}

#[tokio::test]
async fn verified_picker_failures_are_terminal_and_record_safe_attempt_telemetry() {
    for code in [
        "CHATCMD_APP_NOT_FOUND",
        "CHATCMD_APP_AMBIGUOUS",
        "CHATCMD_APP_PICKER_UNAVAILABLE",
        "CHATCMD_APP_UNCONFIRMED",
        "CHATCMD_APP_NOT_CONFIGURED",
        "CHATCMD_APP_BRIDGE_OUTDATED",
    ] {
        let (state, _directory) = fixture().await;
        let Json(result) = subagent_fallback_result(
            State(state.clone()),
            Path(SUBAGENT_ID.to_owned()),
            Json(SubagentFallbackResult {
                completion_evidence: None,
                attempt: 1,
                status: "failed".to_owned(),
                assistant_content: None,
                error_message: Some(code.to_owned()),
                conversation_id: None,
                conversation_url: None,
            }),
        )
        .await
        .expect("picker failure result");
        assert_eq!(result["retryScheduled"], false, "{code}");
        assert_eq!(result["exhausted"], true, "{code}");
        assert_eq!(result["errorCode"], code);

        let run = sqlx::query("SELECT status,fallback_state,fallback_attempts,fallback_error FROM subagent_runs WHERE id=?")
            .bind(SUBAGENT_ID)
            .fetch_one(state.repository.pool())
            .await
            .expect("read terminal picker run");
        assert_eq!(run.get::<String, _>("status"), "failed");
        assert_eq!(run.get::<String, _>("fallback_state"), "exhausted");
        assert_eq!(run.get::<i64, _>("fallback_attempts"), 1);
        assert_eq!(
            run.get::<Option<String>, _>("fallback_error").as_deref(),
            Some(code)
        );

        state.operational_telemetry.flush().await;
        let event = sqlx::query("SELECT task_id,request_id,category,error_code,message FROM telemetry_events WHERE operation='app_picker_failure' AND task_id=?")
            .bind(CHILD_TASK_ID)
            .fetch_one(state.repository.pool())
            .await
            .expect("picker failure telemetry");
        assert_eq!(event.get::<String, _>("task_id"), CHILD_TASK_ID);
        assert_eq!(
            event.get::<Option<String>, _>("request_id").as_deref(),
            Some("subagent:subagent-fallback-api:1")
        );
        assert_eq!(
            event.get::<Option<String>, _>("category").as_deref(),
            Some("CHATCMD_APP_PICKER")
        );
        assert_eq!(
            event.get::<Option<String>, _>("error_code").as_deref(),
            Some(code)
        );
        assert_eq!(event.get::<Option<String>, _>("message"), None);
    }
}
