use super::*;

impl RuntimeHost {
    pub(in crate::runtime_host) async fn call_persisted(
        &self,
        tool: &str,
        mut context: OperationContext,
        arguments: Value,
    ) -> RuntimeResult<Value> {
        // Dispatch is authoritative even if an internal caller reuses a context.
        if context.tool_name != tool {
            tool.clone_into(&mut context.tool_name);
        }
        let telemetry = self.telemetry.start(&context, tool);
        telemetry.set_phase(ToolPhase::Authorizing);
        let span = telemetry.span();
        let started = std::time::Instant::now();
        let transport = context.mcp_session_id.clone();
        let mut correlation = json!({
            "taskProvided": context.task_id.is_some(),
            "turnProvided": context.turn_id.is_some(),
            "transportRef": context.mcp_session_id.as_deref().map(|id|safe_id("transport",&context.agent_id,id)),
        });
        let result = self
            .call_persisted_inner(tool, &mut context, arguments, &telemetry)
            .instrument(span)
            .await;
        if tool.starts_with("blob_") {
            self.telemetry.set_blob_bytes(self.blob_store.usage_bytes());
        }
        let (status, error_code) = match &result {
            Ok(_) => (ToolStatus::Success, None),
            Err(error) if is_timeout_code(&error.code) => {
                (ToolStatus::Timeout, Some(error.code.as_str()))
            }
            Err(error) if is_cancel_code(&error.code) => {
                (ToolStatus::Cancelled, Some(error.code.as_str()))
            }
            Err(error) => (ToolStatus::Failure, Some(error.code.as_str())),
        };
        let usage = result
            .as_ref()
            .ok()
            .map(tool_usage_from_value)
            .unwrap_or_default();
        if result.as_ref().ok().is_some_and(tool_result_has_artifact) {
            telemetry.mark_artifact_created();
        }
        let truncated = result.as_ref().ok().is_some_and(tool_result_is_truncated);
        correlation["logicalSessionRef"] = json!(
            context
                .mcp_session_id
                .as_deref()
                .filter(|id| Some(*id) != transport.as_deref())
                .map(|id| safe_id("session", &context.agent_id, id))
        );
        self.record_tool_telemetry(
            &context,
            tool,
            status,
            started.elapsed(),
            result.as_ref().err(),
            correlation,
        );
        telemetry.finish(status, usage, error_code, truncated);
        result
    }

    async fn call_persisted_inner(
        &self,
        tool: &str,
        context: &mut OperationContext,
        arguments: Value,
        telemetry: &chatcmd_runtime::ToolCallTelemetry,
    ) -> RuntimeResult<Value> {
        self.authorize_tool(&context.agent_id, tool).await?;
        let first_user_message = (tool == "agent_user_message")
            .then(|| arguments.get("content").and_then(Value::as_str))
            .flatten();
        self.ensure_call_identity(context, first_user_message)
            .await?;
        telemetry.update_context(context);
        if let Err(error) = self.authorize_execution(context, tool, &arguments).await {
            self.append_call_event(context, tool, "failed", None, None, Some(&error))
                .await?;
            return Err(error);
        }
        if let Some(task_id) = context.task_id.as_deref()
            && let Err(error) = self.heartbeat_subagent(task_id).await
        {
            tracing::warn!(code = %error.code, "sub-agent activity heartbeat failed");
        }
        telemetry.set_phase(phase_for_tool(tool));
        let _activity_guard = self.activities.register(context, tool, &arguments);
        self.append_call_event(context, tool, "started", Some(&arguments), None, None)
            .await?;

        let dispatch = self.dispatch(tool, context.clone(), arguments);
        tokio::pin!(dispatch);
        let mut heartbeat = tokio::time::interval_at(
            tokio::time::Instant::now() + std::time::Duration::from_secs(10),
            std::time::Duration::from_secs(10),
        );
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let result = loop {
            tokio::select! {
            result = &mut dispatch => break result,
            () = context.cancellation.cancelled() => break {
                let reason = self.activities.stop_reason(&context.request_id);
                // Dropping a dispatch future does not stop an active blocking worker. Continue
                // polling until it reaches a cooperative checkpoint and completes cleanup. If
                // it committed before observing cancellation, preserve the committed result.
                match dispatch.await {
                    Ok(output) => Ok(output),
                    Err(error) if error.code != "operationCancelled" && error.code != "cancelled" => Err(error),
                    Err(_) => Err(RuntimeError::new(
                        "activity_stopped",
                        reason.map_or_else(
                            || "the user stopped this activity after worker cleanup".to_owned(),
                            |value| format!("the user stopped this activity after worker cleanup. Reason: {value}"),
                        ),
                    )),
                }
            },
            _ = heartbeat.tick() => {
                if let Some(task_id) = context.task_id.as_deref()
                    && let Err(error) = self.heartbeat_subagent(task_id).await
                {
                    tracing::warn!(code = %error.code, "sub-agent timer heartbeat failed");
                }
            },
            }
        };
        match result {
            Ok(output) => {
                telemetry.update_usage(tool_usage_from_value(&output));
                telemetry.set_phase(ToolPhase::CleaningUp);
                if let Err(error) = self
                    .append_call_event(context, tool, "succeeded", None, Some(&output), None)
                    .await
                {
                    tracing::warn!(
                        tool,
                        error_code = error.code,
                        "tool succeeded but its bounded timeline event could not be persisted"
                    );
                }
                let output = self
                    .attach_immediate_messages(context, tool, output)
                    .await?;
                Ok(enrich_tool_result(output, context, tool))
            }
            Err(error) => {
                telemetry.set_phase(if is_cancel_code(&error.code) {
                    ToolPhase::RollingBack
                } else {
                    ToolPhase::CleaningUp
                });
                let status = if error.code == "activity_stopped" {
                    "stopped"
                } else {
                    "failed"
                };
                self.append_call_event(context, tool, status, None, None, Some(&error))
                    .await?;
                Err(error)
            }
        }
    }
}
