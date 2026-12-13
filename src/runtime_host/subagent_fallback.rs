use chatcmd_runtime::{OperationContext, RuntimeError, RuntimeResult};
use serde_json::{Value, json};
use sqlx::Row as _;

use super::{RuntimeHost, now_ms};

pub(super) const MAX_EXTENSION_FALLBACK_ATTEMPTS: i64 = 3;

/// Only accept independently provisioned, non-secret picker identities.
/// Never infer a ChatGPT app binding from an MCP profile label or live DOM row.
pub(crate) fn connected_app_id(profile: Option<&str>) -> Option<String> {
    let config = std::env::var("CHATCMD_MCP_APP_IDS").ok()?;
    app_id_from(&config, profile?)
}

fn app_id_from(config: &str, profile: &str) -> Option<String> {
    let bindings: std::collections::HashMap<String, String> = serde_json::from_str(config).ok()?;
    let id = bindings.get(profile)?;
    if profile.trim().is_empty()
        || profile.eq_ignore_ascii_case("chrome")
        || id.eq_ignore_ascii_case("connector_openai_browser")
        || !(1..=160).contains(&id.len())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
        || bindings.values().filter(|value| *value == id).count() != 1
    {
        return None;
    }
    Some(id.clone())
}

/// Browser children own their MCP lifecycle; sampling children use a different protocol.
/// Shared by first dispatch and API retries so both use the same compact routing contract.
pub(crate) fn browser_subagent_prompt(
    agent_name: Option<&str>,
    request: &str,
    subagent_id: &str,
    child_task_id: &str,
) -> String {
    let marker = format!("CMDGPT_SUBAGENT_ID={subagent_id}");
    let request = request
        .trim()
        .strip_suffix(&marker)
        .unwrap_or(request.trim())
        .trim_end();
    let delegated = format!(
        "{request}\n\n{marker}\n\n\
         CHATCMD CHILD ROUTE:\n\
         1. Call agent_user_message first with taskId={child_task_id}, turnId=turn-{subagent_id}, and content set exactly to the marker line above.\n\
         2. Begin task calls after that result has accepted=true and userMessageSynced=true. Reuse its taskId and the same turnId.\n\
         3. Use skill context supplied by the parent. Call skills_list or skill_read only when the objective requires discovery or required context was not supplied.\n\
         4. After all task calls have finished, call agent_turn_complete once with the exact response text, then post that text after accepted=true.\n\
         If a call returns an error, report its exact code and message. Treat it as the result of that call only unless the returned data explicitly says otherwise."
    );
    match agent_name.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => format!("Sử dụng plugin @{name} để thực hiện yêu cầu sau:\n\n{delegated}"),
        None => delegated,
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::{app_id_from, browser_subagent_prompt};

    #[test]
    fn browser_app_binding_requires_unique_profile_and_non_browser_id() {
        let valid = r#"{"OpenCode":"connector_fixture"}"#;
        assert_eq!(
            app_id_from(valid, "OpenCode").as_deref(),
            Some("connector_fixture")
        );
        assert!(app_id_from(valid, "Unknown").is_none());
        for config in [
            r#"{"OpenCode":"connector_openai_browser"}"#,
            r#"{"OpenCode":"same","Other":"same"}"#,
            r#"{"OpenCode":"invalid/link"}"#,
            "{}",
        ] {
            assert!(app_id_from(config, "OpenCode").is_none());
        }
    }

    #[test]
    fn browser_subagent_prompt_uses_marker_only_sync_and_neutral_lifecycle() {
        let initial = browser_subagent_prompt(
            Some("reader"),
            "Inspect files\n\nCMDGPT_SUBAGENT_ID=child-1",
            "child-1",
            "task-child",
        );
        let retry =
            browser_subagent_prompt(Some("reader"), "Inspect files", "child-1", "task-child");
        assert_eq!(initial, retry);
        assert_eq!(initial.matches("CMDGPT_SUBAGENT_ID=").count(), 1);
        assert!(initial.contains("taskId=task-child, turnId=turn-child-1"));
        assert!(initial.contains("content set exactly to the marker line above"));
        assert!(initial.contains("accepted=true and userMessageSynced=true"));
        assert!(initial.contains("Use skill context supplied by the parent"));
        assert!(initial.contains("required context was not supplied"));
        assert!(initial.contains("call agent_turn_complete once"));
        assert!(
            initial.len() < 1_400,
            "browser child routing prompt grew unexpectedly"
        );
        let lower = initial.to_lowercase();
        for phrase in [
            "bypass",
            "disguise",
            "host safety",
            "openai safety",
            "permission denial",
            "safety block",
        ] {
            assert!(
                !lower.contains(phrase),
                "routing prompt contains {phrase:?}"
            );
        }
    }
}

impl RuntimeHost {
    pub(super) async fn request_subagent_extension_fallback(
        &self,
        parent_context: &OperationContext,
        registration: &Value,
        delegated_prompt: &str,
    ) -> RuntimeResult<Value> {
        let subagent_id = registration
            .get("subagentId")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                RuntimeError::new("subagent_registration_invalid", "missing subagentId")
            })?;
        let child_task_id = registration
            .get("childTaskId")
            .or_else(|| registration.get("taskId"))
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                RuntimeError::new("subagent_registration_invalid", "missing childTaskId")
            })?;

        let row = sqlx::query(
            "SELECT parent_task_id,parent_turn_id,name,status,fallback_state,fallback_attempts FROM subagent_runs WHERE id=? AND child_task_id=? LIMIT 1",
        )
        .bind(subagent_id)
        .bind(child_task_id)
        .fetch_optional(self.repository.pool())
        .await
        .map_err(|_| RuntimeError::new("storage_error", "sub-agent fallback state lookup failed"))?
        .ok_or_else(|| RuntimeError::new("not_found", "registered sub-agent was not found"))?;

        let status = row.get::<String, _>("status");
        let fallback_state = row.get::<String, _>("fallback_state");
        let current_attempt = row.get::<i64, _>("fallback_attempts");
        if status != "pending" {
            return Ok(json!({ "attempt": current_attempt, "status": status }));
        }

        if self.subagent_concurrency_limit().await? == 0 {
            return Err(RuntimeError::new(
                "subagents_disabled",
                "Browser child dispatch is disabled by the user.",
            ));
        }
        let attempt =
            if matches!(fallback_state.as_str(), "requested" | "started") && current_attempt > 0 {
                current_attempt
            } else {
                current_attempt.saturating_add(1)
            };
        if attempt > MAX_EXTENSION_FALLBACK_ATTEMPTS {
            return Err(RuntimeError::new(
                "subagent_fallback_exhausted",
                "ChatGPT extension fallback exhausted its retry limit",
            ));
        }

        let now = now_ms();
        sqlx::query(
            "UPDATE subagent_runs SET fallback_state='requested',fallback_attempts=?,fallback_error=NULL,updated_at_ms=? WHERE id=? AND status='pending'",
        )
        .bind(attempt)
        .bind(now)
        .bind(subagent_id)
        .execute(self.repository.pool())
        .await
        .map_err(|_| RuntimeError::new("storage_error", "sub-agent fallback request could not be persisted"))?;
        let agent_name =
            sqlx::query_scalar::<_, String>("SELECT name FROM mcp_agents WHERE id=? LIMIT 1")
                .bind(&parent_context.agent_id)
                .fetch_optional(self.repository.pool())
                .await
                .ok()
                .flatten();
        let app_id = connected_app_id(agent_name.as_deref());
        let dispatch_facts = json!({
            "connectedAppConfigured": app_id.is_some(),
            "dispatchRoute": "extensionFallback", "dispatchMode": "extensionFallback",
            "requestedModel": registration.get("requestedModel").and_then(Value::as_str),
            "effectiveModel": Value::Null, "effectiveModelVerified": false
        });
        let _ = self
            .record_subagent_dispatch_facts(child_task_id, &dispatch_facts)
            .await;

        let parent_task_id = row.get::<String, _>("parent_task_id");
        let parent_turn_id = row.get::<String, _>("parent_turn_id");
        let name = row.get::<String, _>("name");
        let project_folder = sqlx::query_scalar::<_, String>(
            "SELECT project_folder FROM tasks WHERE id=? AND project_folder IS NOT NULL LIMIT 1",
        )
        .bind(&parent_task_id)
        .fetch_optional(self.repository.pool())
        .await
        .ok()
        .flatten();
        let submitted_content = browser_subagent_prompt(
            agent_name.as_deref(),
            delegated_prompt,
            subagent_id,
            child_task_id,
        );
        self.publish_event(
            format!("subagent-fallback-requested-{subagent_id}-{attempt}"),
            "subagent.fallback_requested",
            Some(parent_task_id.clone()),
            None,
            Some(parent_turn_id.clone()),
            json!({
                "subagentId": subagent_id,
                "parentTaskId": parent_task_id,
                "parentTurnId": parent_turn_id,
                "childTaskId": child_task_id,
                "name": name,
                "agentName": agent_name,
                "connectedAppId": app_id,
                "projectFolder": project_folder,
                "submittedContent": submitted_content,
                "attempt": attempt,
                "maxAttempts": MAX_EXTENSION_FALLBACK_ATTEMPTS,
                "parentRequestId": parent_context.request_id
            }),
        );
        Ok(json!({ "attempt": attempt, "maxAttempts": MAX_EXTENSION_FALLBACK_ATTEMPTS }))
    }
}
