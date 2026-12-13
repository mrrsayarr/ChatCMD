//! Durable dispatch facts for one child, stored like the grant diagnostic:
//! one deterministic system timeline event merged in place by the server.
//! Requested labels and browser routes never prove an effective model.
use serde_json::{Value, json};

pub const MAX_MODEL_CHARS: usize = 200;

pub fn event_id(subagent_id: &str) -> String {
    format!("subagent-dispatch:{subagent_id}")
}

pub fn normalize_model(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.chars().take(MAX_MODEL_CHARS).collect())
}

pub fn normalize_route(value: Option<&str>) -> Option<&'static str> {
    match value?.trim() {
        "samplingTools" => Some("samplingTools"),
        "samplingText" => Some("samplingText"),
        "extensionFallback" => Some("extensionFallback"),
        "localWorker" => Some("localWorker"),
        _ => None,
    }
}

/// Single sanitization rule shared by every reader of the dispatch event.
pub fn facts_value(
    requested_model: Option<&str>,
    dispatch_route: Option<&str>,
    effective_model: Option<&str>,
    effective_model_verified: bool,
) -> Value {
    let route = normalize_route(dispatch_route).unwrap_or("unknown");
    let effective = if effective_model_verified && route.starts_with("sampling") {
        normalize_model(effective_model)
    } else {
        None
    };
    json!({
        "requestedModel": normalize_model(requested_model),
        "dispatchRoute": route,
        "dispatchMode": route,
        "effectiveModel": effective.as_deref(),
        "effectiveModelVerified": effective.is_some()
    })
}
