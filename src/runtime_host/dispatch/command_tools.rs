use std::path::{Path, PathBuf};

use chatcmd_runtime::{
    CommandRunRequest, CommandTerminalState, OperationContext, RuntimeError, RuntimeResult,
};
use serde_json::{Value, json};

use super::super::{RuntimeHost, parse, value};
use super::path_scopes;

impl RuntimeHost {
    pub(super) async fn dispatch_command_run(
        &self,
        context: &OperationContext,
        arguments: Value,
        project_folder: Option<&Path>,
        task_path_scopes: &[PathBuf],
    ) -> RuntimeResult<Value> {
        let mut input: CommandRunRequest = parse(arguments)?;
        if input.cwd.is_relative() {
            input.cwd = project_folder
                .map(|folder| folder.join(&input.cwd))
                .ok_or_else(project_folder_required)?;
        }
        let mut scopes = task_path_scopes.to_vec();
        if let Some(scope) = path_scopes::scope_for_path(&input.cwd) {
            scopes.push(scope);
            scopes.sort();
            scopes.dedup();
        }
        let workspace = self.workspace.with_additional_scopes(&scopes)?;
        let command = self.command.with_workspace(workspace);
        let result = command.run(context, input).await?;
        if result.terminal_state == CommandTerminalState::SpawnFailed {
            self.record_diagnostic(crate::operational_telemetry::DiagnosticEvent {
                event_key: &format!("command-spawn:{}", context.request_id),
                category: if cfg!(windows) {
                    "WINDOWS_RUNTIME"
                } else {
                    "PTY_RUNTIME"
                },
                severity: "error",
                component: "runtime",
                operation: "command_run",
                error_code: Some("spawn_failed"),
                outcome: "failure",
                message: "command executable could not be started",
                task_id: context.task_id.as_deref(),
                turn_id: context.turn_id.as_deref(),
                request_id: Some(&context.request_id),
                agent_id: Some(&context.agent_id),
                execution_route: Some("mcp"),
                retryable: Some(false),
                details: Some(json!({"terminalState": "spawnFailed"})),
            });
        }
        value(result)
    }
}

fn project_folder_required() -> RuntimeError {
    RuntimeError::new(
        "project_folder_required",
        "relative command cwd requires the task project folder; otherwise provide an absolute cwd",
    )
}
