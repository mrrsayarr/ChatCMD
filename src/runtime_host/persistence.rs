mod calls;
mod sessions;

use chatcmd_core::{
    ActorKind, Artifact, ArtifactId, ArtifactStore as _, EventId, EventKind, SessionId, TaskId,
    TaskStatus, TaskStore as _, TerminalEventChunk, TerminalEventStore as _, TerminalSession,
    TerminalSessionStatus, TimelineEvent, TurnId,
};
use chatcmd_runtime::{
    OperationContext, RuntimeError, RuntimeResult, ToolPhase, ToolStatus, ToolUsage,
};
use serde_json::{Value, json};
use sqlx::Row as _;
use tracing::Instrument as _;
use uuid::Uuid;

use super::{
    RuntimeHost, invalid, now_ms, storage_error,
    tool_event_projection::{EventLimits, bounded_error_message, project},
    user_message::compact_task_title,
};

impl RuntimeHost {
    pub(super) async fn append_call_event(
        &self,
        context: &OperationContext,
        tool: &str,
        status: &str,
        input: Option<&Value>,
        output: Option<&Value>,
        error: Option<&RuntimeError>,
    ) -> RuntimeResult<()> {
        let task_id = required_task_id(context)?;
        let turn_id = required_turn_id(context)?;
        let session_id = required_session_id(context)?;
        let key = safe_id(
            "mcp-event",
            &context.agent_id,
            &format!("{}\0{status}", context.request_id),
        );
        let limits = EventLimits::default();
        let mut received_bytes = 0_u64;
        let mut redactions = 0_u64;
        let mut truncated = false;
        let mut externalized_bytes = 0_u64;
        let mut externalization_failed = false;
        let mut payload = json!({
            "activityId": context.request_id,
            "tool": tool,
            "status": status,
            "schemaVersion": 2
        });
        if let Some(value) = input {
            let projection = project(tool, value, limits);
            received_bytes = received_bytes
                .saturating_add(u64::try_from(projection.received_bytes).unwrap_or(u64::MAX));
            redactions = redactions
                .saturating_add(u64::try_from(projection.redactions.len()).unwrap_or(u64::MAX));
            truncated |= projection.truncated;
            add_projection_metadata(&mut payload, "input", &projection);
            payload["input"] = projection.public_summary;
        }
        if let Some(value) = output {
            let projection = project(tool, value, limits);
            received_bytes = received_bytes
                .saturating_add(u64::try_from(projection.received_bytes).unwrap_or(u64::MAX));
            redactions = redactions
                .saturating_add(u64::try_from(projection.redactions.len()).unwrap_or(u64::MAX));
            truncated |= projection.truncated;
            add_projection_metadata(&mut payload, "output", &projection);
            if should_externalize_tool_output(tool, &projection) {
                match self
                    .externalize_tool_output(context, value, projection.received_bytes)
                    .await
                {
                    Ok(Some((artifact_id, size_bytes))) => {
                        externalized_bytes = externalized_bytes.saturating_add(size_bytes);
                        payload["payloadExternalized"] = Value::Bool(true);
                        payload["artifactRef"] = Value::String(artifact_id);
                        payload["artifactSizeBytes"] = json!(size_bytes);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        externalization_failed = true;
                        payload["externalizationFailed"] = Value::Bool(true);
                        payload["externalizationErrorCode"] = Value::String(error.code);
                    }
                }
            }
            payload["output"] = projection.public_summary;
        }
        if let Some(value) = error {
            payload["errorCode"] = Value::String(value.code.clone());
            let (message, error_truncated) = bounded_error_message(&value.message, limits);
            payload["errorMessage"] = Value::String(message);
            if error_truncated {
                payload["errorTruncated"] = Value::Bool(true);
                truncated = true;
            }
        }
        let event_kind = if status == "started" || status == "pending_approval" {
            EventKind::ToolCall
        } else {
            EventKind::ToolResult
        };
        let task_value = task_id.as_str().to_owned();
        let turn_value = turn_id.as_str().to_owned();
        let session_value = session_id.as_str().to_owned();
        let payload_json = payload.to_string();
        let payload_bytes = u64::try_from(payload_json.len()).unwrap_or(u64::MAX);
        let event = TimelineEvent {
            id: EventId::new(key.clone()).map_err(|error| invalid("eventId", error))?,
            task_id,
            turn_id: Some(turn_id),
            session_id: Some(session_id),
            actor: ActorKind::Tool,
            kind: event_kind,
            idempotency_key: key.clone(),
            payload_json,
            metadata_json: None,
            created_at_ms: now_ms(),
        };
        self.repository
            .append_timeline_events(&[event])
            .await
            .map_err(storage_error)?;
        self.telemetry.record_event_projection(
            received_bytes,
            payload_bytes,
            payload_bytes,
            externalized_bytes,
            redactions,
            truncated,
            externalization_failed,
        );
        self.publish_event(
            key,
            event_kind.as_str(),
            Some(task_value),
            Some(session_value),
            Some(turn_value),
            payload,
        );
        Ok(())
    }

    async fn externalize_tool_output(
        &self,
        context: &OperationContext,
        value: &Value,
        received_bytes: usize,
    ) -> RuntimeResult<Option<(String, u64)>> {
        if received_bytes < 128 * 1024 {
            return Ok(None);
        }
        let managed = self
            .blob_store
            .store_artifact_json(context, value, 24 * 60 * 60)?;
        self.telemetry.set_blob_bytes(self.blob_store.usage_bytes());
        let managed_size_bytes = managed.size_bytes;
        let artifact_id = ArtifactId::new(format!("artifact-{}", Uuid::new_v4()))
            .map_err(|error| invalid("artifactId", error))?;
        let size_bytes = i64::try_from(managed_size_bytes).map_err(|_| {
            RuntimeError::new("artifactTooLarge", "artifact size cannot be represented")
        })?;
        let timestamp = now_ms();
        let artifact = Artifact {
            id: artifact_id.clone(),
            task_id: required_task_id(context)?,
            // artifact_registry.session_id references terminal_sessions, not MCP sessions.
            session_id: None,
            relative_path: format!("{}{}", super::MANAGED_ARTIFACT_PREFIX, managed.content_ref),
            media_type: Some("application/vnd.chatcmd.tool-output+json".to_owned()),
            size_bytes,
            sha256_hex: Some(managed.sha256),
            created_at_ms: timestamp,
            updated_at_ms: timestamp,
        };
        self.repository
            .register_artifact(&artifact)
            .await
            .map_err(storage_error)?;
        Ok(Some((artifact_id.into_string(), managed_size_bytes)))
    }
}

fn phase_for_tool(tool: &str) -> ToolPhase {
    if matches!(tool, "fs_search" | "fs_find" | "fs_list" | "fs_list_v2") {
        ToolPhase::Scanning
    } else if matches!(tool, "fs_read_text" | "fs_read_text_v2" | "fs_stat") {
        ToolPhase::Reading
    } else if tool.starts_with("fs_") {
        ToolPhase::Staging
    } else if tool.starts_with("git_") {
        ToolPhase::Committing
    } else if tool.starts_with("shell_") || tool.starts_with("process_") {
        ToolPhase::ProcessRunning
    } else if tool.starts_with("blob_") || tool.starts_with("task_artifact_") {
        ToolPhase::ArtifactWriting
    } else if tool == "agent_plan_question" {
        ToolPhase::WaitingApproval
    } else if tool.starts_with("agent_subagent_") {
        ToolPhase::WaitingSubagent
    } else {
        ToolPhase::Syncing
    }
}

fn tool_usage_from_value(value: &Value) -> ToolUsage {
    let mut usage: ToolUsage = value
        .get("usage")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    if usage.output_bytes == 0 {
        usage.output_bytes = serde_json::to_vec(value)
            .map(|bytes| u64::try_from(bytes.len()).unwrap_or(u64::MAX))
            .unwrap_or(0);
    }
    usage
}

fn tool_result_is_truncated(value: &Value) -> bool {
    value
        .get("truncation")
        .and_then(|value| value.get("truncated"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            value
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
}

fn tool_result_has_artifact(value: &Value) -> bool {
    ["contentRef", "content_ref", "artifactRef", "artifact_ref"]
        .into_iter()
        .any(|key| value.get(key).is_some_and(|value| !value.is_null()))
}

fn should_externalize_tool_output(
    tool: &str,
    projection: &super::tool_event_projection::ToolEventProjection,
) -> bool {
    projection.received_bytes >= 128 * 1024
        && matches!(
            tool,
            "fs_read_text" | "fs_read_text_v2" | "git_diff" | "git_show"
        )
}

fn is_cancel_code(code: &str) -> bool {
    matches!(
        code,
        "operationCancelled" | "cancelled" | "activity_stopped"
    )
}

fn is_timeout_code(code: &str) -> bool {
    matches!(code, "timeBudgetExceeded" | "timeout" | "timed_out")
}

fn add_projection_metadata(
    payload: &mut Value,
    direction: &str,
    projection: &super::tool_event_projection::ToolEventProjection,
) {
    payload[format!("{direction}BytesReceived")] = json!(projection.received_bytes);
    payload[format!("{direction}BytesProjected")] = json!(projection.projected_bytes);
    if projection.truncated {
        payload["payloadTruncated"] = Value::Bool(true);
    }
    if !projection.redactions.is_empty() {
        payload["redactions"] = json!(projection.redactions);
    }
}

fn enrich_tool_result(value: Value, context: &OperationContext, tool: &str) -> Value {
    let mut object = match value {
        Value::Object(object) => object,
        other => {
            let mut object = serde_json::Map::new();
            object.insert("result".to_owned(), other);
            object
        }
    };
    if let Some(task_id) = context.task_id.as_deref() {
        object.insert("taskId".to_owned(), Value::String(task_id.to_owned()));
    }
    if let Some(turn_id) = context.turn_id.as_deref() {
        object.insert("turnId".to_owned(), Value::String(turn_id.to_owned()));
    }
    if let Some(session_id) = context.mcp_session_id.as_deref() {
        object
            .entry("sessionId".to_owned())
            .or_insert_with(|| Value::String(session_id.to_owned()));
    }
    if tool == "agent_user_message"
        && object.get("userMessageSynced") == Some(&Value::Bool(true))
        && let (Some(task), Some(turn)) = (&context.task_id, &context.turn_id)
    {
        // A Code Mode client can spread this object into every tool in this turn.
        // Never propagate a transport, request ID or an execution grant.
        object.insert(
            "nextCallContext".into(),
            json!({"taskId":task,"turnId":turn}),
        );
    }
    let completed = tool == "agent_turn_complete";
    object.insert("requiresFinalization".to_owned(), Value::Bool(!completed));
    if completed {
        object.insert("completed".to_owned(), Value::Bool(true));
        object.insert(
            "continuationInstruction".to_owned(),
            Value::String(
                "Reply to the user with the exact content passed to agent_turn_complete. Reuse this taskId on later turns in the same chat."
                    .to_owned(),
            ),
        );
    } else {
        object.insert(
            "finalizer".to_owned(),
            Value::String("agent_turn_complete".to_owned()),
        );
    }
    Value::Object(object)
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::enrich_tool_result;
    use chatcmd_runtime::OperationContext;
    use serde_json::json;

    #[test]
    fn sync_returns_only_reusable_turn_arguments_for_code_mode() {
        let mut context = OperationContext::new("request", "agent", "agent_user_message");
        context.task_id = Some("bound-task".into());
        context.turn_id = Some("bound-turn".into());
        context.mcp_session_id = Some("do-not-forward".into());
        let sync = enrich_tool_result(
            json!({"accepted":true,"userMessageSynced":true}),
            &context,
            "agent_user_message",
        );
        assert_eq!(
            sync["nextCallContext"],
            json!({"taskId":"bound-task","turnId":"bound-turn"})
        );
        let result = enrich_tool_result(json!({}), &context, "fs_list");
        assert!(result.get("nextCallContext").is_none());
    }

    #[test]
    fn enrichment_preserves_tool_session_but_keeps_parent_task_correlation() {
        let mut context = OperationContext::new("request", "agent", "test_tool");
        context.task_id = Some("parent-task".to_owned());
        context.turn_id = Some("parent-turn".to_owned());
        context.mcp_session_id = Some("logical-mcp-session".to_owned());
        let result = enrich_tool_result(
            json!({
                "taskId": "child-task",
                "turnId": "child-turn",
                "sessionId": "physical-shell-session"
            }),
            &context,
            "test_tool",
        );
        assert_eq!(result["taskId"], "parent-task");
        assert_eq!(result["turnId"], "parent-turn");
        assert_eq!(result["sessionId"], "physical-shell-session");
    }

    #[test]
    fn enrichment_adds_missing_context_correlation_ids() {
        let mut context = OperationContext::new("request", "agent", "test_tool");
        context.task_id = Some("task".to_owned());
        context.turn_id = Some("turn".to_owned());
        context.mcp_session_id = Some("session".to_owned());
        let result = enrich_tool_result(json!({"accepted":true}), &context, "test_tool");
        assert_eq!(result["taskId"], "task");
        assert_eq!(result["turnId"], "turn");
        assert_eq!(result["sessionId"], "session");
    }
}

fn required_task_id(context: &OperationContext) -> RuntimeResult<TaskId> {
    TaskId::new(context.task_id.as_deref().unwrap_or_default())
        .map_err(|error| invalid("taskId", error))
}

fn required_turn_id(context: &OperationContext) -> RuntimeResult<TurnId> {
    TurnId::new(context.turn_id.as_deref().unwrap_or_default())
        .map_err(|error| invalid("turnId", error))
}

fn required_session_id(context: &OperationContext) -> RuntimeResult<SessionId> {
    SessionId::new(context.mcp_session_id.as_deref().unwrap_or_default())
        .map_err(|error| invalid("sessionId", error))
}

fn safe_id(prefix: &str, agent_id: &str, scope: &str) -> String {
    let material = format!("{prefix}\0agent:{agent_id}\0scope:{scope}");
    format!(
        "{prefix}-{}",
        Uuid::new_v5(&Uuid::NAMESPACE_OID, material.as_bytes())
    )
}
