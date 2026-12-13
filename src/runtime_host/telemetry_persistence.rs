use std::time::Duration;

use chatcmd_runtime::{OperationContext, RuntimeError, ToolStatus};

use crate::operational_telemetry::{
    DiagnosticEvent, TelemetryRecord, TelemetryRetention, sanitize_details, sanitize_message,
    stable_event_id,
};

use super::RuntimeHost;

impl RuntimeHost {
    pub(crate) fn start_operational_telemetry(&self) -> Option<tokio::task::JoinHandle<()>> {
        self.telemetry_store.start_writer(
            self.repository.pool().clone(),
            TelemetryRetention::from_env(),
        )
    }

    pub(crate) fn operational_telemetry_store(
        &self,
    ) -> crate::operational_telemetry::OperationalTelemetryStore {
        self.telemetry_store.clone()
    }

    pub(super) fn record_tool_telemetry(
        &self,
        context: &OperationContext,
        tool: &str,
        status: ToolStatus,
        elapsed: Duration,
        error: Option<&RuntimeError>,
        correlation: serde_json::Value,
    ) {
        let outcome = match status {
            ToolStatus::Success => "success",
            ToolStatus::Failure => "failure",
            ToolStatus::Cancelled => "cancelled",
            ToolStatus::Timeout => "timeout",
        };
        let severity = match status {
            ToolStatus::Success => "info",
            ToolStatus::Cancelled | ToolStatus::Timeout => "warning",
            ToolStatus::Failure => "error",
        };
        let (category, retryable) = match error {
            Some(error) => classify_error(&error.code, tool),
            None => (None, None),
        };
        let duration_ms = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
        let event_id = stable_event_id(
            "tool",
            &format!("{}\0{}\0{tool}", context.agent_id, context.request_id),
        );
        // Runtime error text can embed argv, paths, response bodies or access links.
        // Keep the structured code and category instead of storing free-form text.
        let message = None;
        self.telemetry_store.record(TelemetryRecord {
            event_id,
            occurred_at_ms: crate::operational_telemetry::now_ms(),
            kind: "tool_call",
            severity,
            component: "mcp",
            operation: tool.to_owned(),
            tool_name: Some(tool.to_owned()),
            category,
            error_code: error.map(|e| e.code.clone()),
            outcome,
            duration_ms: Some(duration_ms),
            task_id: context.task_id.clone(),
            turn_id: context.turn_id.clone(),
            request_id: Some(context.request_id.clone()),
            agent_id: Some(context.agent_id.clone()),
            execution_route: Some("mcp".to_owned()),
            retryable,
            message,
            details: sanitize_details(&correlation),
        });
    }

    pub(crate) fn record_diagnostic(&self, event: DiagnosticEvent<'_>) {
        let event_id =
            stable_event_id("diag", &format!("{}\0{}", event.component, event.event_key));
        self.telemetry_store.record(TelemetryRecord {
            event_id,
            occurred_at_ms: crate::operational_telemetry::now_ms(),
            kind: "diagnostic",
            severity: event.severity,
            component: event.component,
            operation: event.operation.to_owned(),
            tool_name: None,
            category: Some(event.category),
            error_code: event.error_code.map(str::to_owned),
            outcome: event.outcome,
            duration_ms: None,
            task_id: event.task_id.map(str::to_owned),
            turn_id: event.turn_id.map(str::to_owned),
            request_id: event.request_id.map(str::to_owned),
            agent_id: event.agent_id.map(str::to_owned),
            execution_route: event.execution_route.map(str::to_owned),
            retryable: event.retryable,
            message: sanitize_message(event.message),
            details: event.details.as_ref().and_then(sanitize_details),
        });
    }
}

/// Map a runtime error code to a diagnostic category. This is classification
/// from the error contract, not a claim about the underlying root cause.
fn classify_error(code: &str, tool: &str) -> (Option<&'static str>, Option<bool>) {
    match code {
        "unauthorized"
        | "policy_denied"
        | "conversation_approval_denied"
        | "origin_denied"
        | "origin_validation_failed"
        | "query_token_rejected"
        | "conversation_identity_conflict" => (Some("AUTHORIZATION"), Some(false)),
        "user_message_sync_required" | "conversation_identity_unbound" | "conversation_stopped" => {
            (Some("USER_MESSAGE_SYNC"), Some(true))
        }
        "project_folder_required"
        | "path_outside_workspace"
        | "workspace_root_required"
        | "invalid_path" => (Some("WORKSPACE_RESOLUTION"), Some(false)),
        "not_found"
        | "io_error"
        | "source_changed"
        | "text_match_count_mismatch"
        | "invalid_text_replacement"
        | "targetMissing"
        | "legacyReplaceFileTooLarge" => (Some("FILESYSTEM"), Some(true)),
        "storage_error" | "conflict" => (Some("DATABASE"), Some(true)),
        "active_tools_running" | "final_response_required" | "subagent_lease_lost" => {
            (Some("AGENT_DISPATCH"), Some(true))
        }
        "operationCancelled" | "cancelled" | "activity_stopped" => {
            (Some("AGENT_DISPATCH"), Some(true))
        }
        "timeBudgetExceeded" | "timeout" | "timed_out" => (Some("PTY_RUNTIME"), Some(true)),
        _ if tool.starts_with("shell_")
            || tool == "command_run"
            || tool.starts_with("process_") =>
        {
            (Some("PTY_RUNTIME"), None)
        }
        _ if tool.starts_with("fs_") || tool.starts_with("git_") || tool.starts_with("blob_") => {
            (Some("FILESYSTEM"), None)
        }
        _ if tool.starts_with("agent_subagent_") => (Some("AGENT_DISPATCH"), None),
        _ => (Some("UNKNOWN"), None),
    }
}
