use chatcmd_runtime::{OperationContext, RuntimeError, RuntimeResult};
use serde_json::{Value, json};

use super::{RuntimeHost, completion_report::CompleteInput, parse};

impl RuntimeHost {
    pub(super) async fn complete_agent_turn(
        &self,
        context: &OperationContext,
        arguments: Value,
    ) -> RuntimeResult<Value> {
        let input: CompleteInput = parse(arguments)?;
        if let (Some(task_id), Some(turn_id)) =
            (context.task_id.as_deref(), context.turn_id.as_deref())
            && self.activities.has_active_turn(task_id, turn_id)
        {
            crate::log_helper::log_issue(
                file!(),
                line!(),
                &format!(
                    "active_tools_running: agent_turn_complete rejected; taskId={task_id}; turnId={turn_id}"
                ),
            );
            return Err(RuntimeError::new(
                "active_tools_running",
                "one or more tools are still running in this turn; wait for them to finish before completing the turn",
            ));
        }
        if input.content.trim().is_empty() {
            return Err(RuntimeError::new(
                "final_response_required",
                "final content must not be empty",
            ));
        }
        // A turn has at most one accepted MCP finalizer. A retry with another
        // requestId must not append a second final response or quality report.
        // The persisted keys are task+turn based, so this flag is only for the
        // response; the normal path still restores the completed task state.
        // Browser-final recovery is a different provider event and is not
        // collapsed here.
        let duplicate = if let (Some(task_id), Some(turn_id)) =
            (context.task_id.as_deref(), context.turn_id.as_deref())
        {
            existing_mcp_completion(self, task_id, turn_id).await?
        } else {
            false
        };
        self.ensure_subagents_finished(context).await?;
        let quality = self.normalize_completion_report(context, &input).await;
        // Persist metadata first so readers of the subsequent final answer see its outcome.
        self.persist_completion_report(context, &quality).await;
        let result = self
            .save_agent_event(
                context,
                "completed",
                &input.content,
                input.suggested_title.as_deref(),
            )
            .await?;
        self.demote_immediate_messages(context).await?;
        let mut result = result;
        result["qualityReport"] = quality;
        if duplicate {
            result["duplicate"] = json!(true);
        }
        Ok(result)
    }
}

/// True when this task+turn already has a persisted MCP finalizer.
/// The first persisted finalizer remains authoritative; later requestIds are
/// duplicates, not new completions.
async fn existing_mcp_completion(
    host: &RuntimeHost,
    task_id: &str,
    turn_id: &str,
) -> RuntimeResult<bool> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM timeline_events WHERE task_id=? AND turn_id=? AND actor='assistant' AND kind='status' AND json_extract(payload_json,'$.tool')='agent_turn_complete' AND json_extract(payload_json,'$.status')='completed' AND COALESCE(json_extract(payload_json,'$.provider'),'')<>'chatgpt_web')",
    )
    .bind(task_id)
    .bind(turn_id)
    .fetch_one(host.repository.pool())
    .await
    .map_err(|_| RuntimeError::new("storage_error", "finalizer idempotency lookup failed"))?;
    Ok(exists != 0)
}
