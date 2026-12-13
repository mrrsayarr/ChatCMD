use super::*;

/// Merge server-owned dispatch facts into the child's one deterministic
/// `subagent-dispatch:<id>` system timeline event (same durable mechanism as
/// the approval-grant diagnostic). The read-merge-write runs in one
/// `BEGIN IMMEDIATE` transaction so concurrent writers serialize on SQLite's
/// writer lock instead of overwriting each other from stale snapshots, and
/// the realtime event is published only after commit. The first stored model
/// hint wins, unknown routes never replace a real route, route-only or
/// unverified records for the same sampling route retain the verified model,
/// and a browser route drops any effective model.
impl RuntimeHost {
    pub(crate) async fn record_subagent_dispatch_facts(
        &self,
        child_task_id: &str,
        facts: &Value,
    ) -> RuntimeResult<()> {
        use chatcmd_storage::subagent_dispatch as dispatch;
        let mut transaction = self
            .repository
            .pool()
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| {
                RuntimeError::new("storage_error", "sub-agent dispatch transaction failed")
            })?;
        let row = sqlx::query(
            "SELECT id,parent_task_id,parent_turn_id,name FROM subagent_runs WHERE child_task_id=? LIMIT 1",
        )
        .bind(child_task_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| RuntimeError::new("storage_error", "sub-agent dispatch lookup failed"))?;
        let Some(row) = row else {
            return Err(RuntimeError::new(
                "not_found",
                "registered sub-agent was not found",
            ));
        };
        let subagent_id = row.get::<String, _>("id");
        let parent_task_id = row.get::<String, _>("parent_task_id");
        let parent_turn_id = row.get::<String, _>("parent_turn_id");
        let name = row.get::<String, _>("name");
        let key = dispatch::event_id(&subagent_id);
        let existing = sqlx::query_scalar::<_, Option<String>>(
            "SELECT payload_json FROM timeline_events WHERE event_id=? AND task_id=? LIMIT 1",
        )
        .bind(&key)
        .bind(child_task_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| RuntimeError::new("storage_error", "sub-agent dispatch read failed"))?
        .flatten()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!({}));
        let text = |source: &Value, field: &str| {
            source
                .get(field)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
        };
        let incoming_requested = text(facts, "requestedModel").or_else(|| text(facts, "model"));
        let requested = text(&existing, "requestedModel").or(incoming_requested);
        let incoming_route = dispatch::normalize_route(
            facts
                .get("dispatchRoute")
                .and_then(Value::as_str)
                .or_else(|| facts.get("dispatchMode").and_then(Value::as_str)),
        );
        let existing_route =
            dispatch::normalize_route(existing.get("dispatchRoute").and_then(Value::as_str));
        let route = incoming_route.or(existing_route);
        let incoming_verified_model =
            if facts.get("effectiveModelVerified").and_then(Value::as_bool) == Some(true) {
                text(facts, "effectiveModel")
            } else {
                None
            };
        let existing_verified_model = if existing
            .get("effectiveModelVerified")
            .and_then(Value::as_bool)
            == Some(true)
        {
            text(&existing, "effectiveModel")
        } else {
            None
        };
        // A route-only/unverified record for the same route (or with no valid
        // route, which keeps the existing one) must not erase a verified
        // sampling model; `facts_value` additionally drops browser models.
        let retain_existing = existing_verified_model.is_some()
            && route == existing_route
            && route.is_some_and(|route| route.starts_with("sampling"));
        let (effective, verified) = if incoming_verified_model.is_some() {
            (incoming_verified_model, true)
        } else if retain_existing {
            (existing_verified_model, true)
        } else {
            (None, false)
        };
        let sanitized =
            dispatch::facts_value(requested.as_deref(), route, effective.as_deref(), verified);
        let mut payload = json!({
            "status": "subagent_dispatch", "subagentId": subagent_id,
            "childTaskId": child_task_id, "name": name,
        });
        payload
            .as_object_mut()
            .expect("static object")
            .extend(sanitized.as_object().expect("static object").clone());
        if route == Some("extensionFallback")
            && let Some(configured) = facts
                .get("connectedAppConfigured")
                .or_else(|| existing.get("connectedAppConfigured"))
                .and_then(Value::as_bool)
        {
            payload["connectedAppConfigured"] = json!(configured);
        }
        let now = now_ms();
        sqlx::query("INSERT INTO timeline_events(event_id,task_id,turn_id,session_id,actor,kind,idempotency_key,payload_json,metadata_json,created_at_ms) VALUES(?,?,NULL,NULL,'system','status',?,?,NULL,?) ON CONFLICT(event_id) DO UPDATE SET payload_json=excluded.payload_json,created_at_ms=excluded.created_at_ms")
            .bind(&key)
            .bind(child_task_id)
            .bind(&key)
            .bind(payload.to_string())
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| RuntimeError::new("storage_error", "sub-agent dispatch facts could not be persisted"))?;
        transaction.commit().await.map_err(|_| {
            RuntimeError::new(
                "storage_error",
                "sub-agent dispatch facts could not be committed",
            )
        })?;
        self.publish_event(
            format!("subagent-dispatch-{subagent_id}-{now}"),
            "subagent.dispatch",
            Some(parent_task_id),
            Some(child_task_id.to_owned()),
            Some(parent_turn_id),
            payload,
        );
        Ok(())
    }

    pub(in crate::runtime_host) async fn requested_model_for_subagent(
        &self,
        subagent_id: &str,
    ) -> Option<String> {
        let key = chatcmd_storage::subagent_dispatch::event_id(subagent_id);
        let raw = sqlx::query_scalar::<_, Option<String>>(
            "SELECT json_extract(payload_json,'$.requestedModel') FROM timeline_events WHERE event_id=? LIMIT 1",
        )
        .bind(&key)
        .fetch_optional(self.repository.pool())
        .await
        .ok()
        .flatten()
        .flatten()?;
        chatcmd_storage::subagent_dispatch::normalize_model(Some(&raw))
    }
}
