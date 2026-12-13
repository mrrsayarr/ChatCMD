use std::sync::Arc;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::operational_telemetry::{EventQuery, StoredTelemetryEvent};
use crate::websocket::AppState;

use super::{Problem, db_problem, iso_ms};

const MAX_RANGE_MS: i64 = 366 * 24 * 60 * 60 * 1_000;
const DEFAULT_RANGE_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
const MAX_PAGE_SIZE: i64 = 200;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RangeQuery {
    pub(super) from_ms: Option<i64>,
    pub(super) to_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EventsQuery {
    pub(super) from_ms: Option<i64>,
    pub(super) to_ms: Option<i64>,
    severity: Option<String>,
    component: Option<String>,
    category: Option<String>,
    tool: Option<String>,
    task_id: Option<String>,
    q: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(super) fn bounded_range(from_ms: Option<i64>, to_ms: Option<i64>) -> Result<(i64, i64), Problem> {
    let now = crate::operational_telemetry::now_ms();
    let to_ms = to_ms.unwrap_or(now);
    let from_ms = from_ms.unwrap_or_else(|| to_ms.saturating_sub(DEFAULT_RANGE_MS));
    if from_ms >= to_ms {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "Invalid time range",
            "fromMs must be earlier than toMs.",
        ));
    }
    if to_ms.saturating_sub(from_ms) > MAX_RANGE_MS {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "Invalid time range",
            "The requested range is larger than 366 days.",
        ));
    }
    Ok((from_ms, to_ms))
}

fn bounded_text(value: Option<String>, max: usize) -> Option<String> {
    value
        .map(|value| value.trim().chars().take(max).collect::<String>())
        .filter(|value| !value.is_empty())
}

pub(super) async fn telemetry_summary(
    State(state): State<Arc<AppState>>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<Value>, Problem> {
    let (from_ms, to_ms) = bounded_range(query.from_ms, query.to_ms)?;
    let summary =
        crate::operational_telemetry::query_summary(state.repository.pool(), from_ms, to_ms)
            .await
            .map_err(db_problem)?;
    Ok(Json(json!({
        "fromMs": from_ms,
        "toMs": to_ms,
        "from": iso_ms(from_ms),
        "to": iso_ms(to_ms),
        "totals": summary.totals,
        "tools": summary.tools,
        "daily": summary.daily,
        "diagnostics": summary.diagnostics,
    })))
}

pub(super) async fn telemetry_events(
    State(state): State<Arc<AppState>>,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, Problem> {
    let (from_ms, to_ms) = bounded_range(query.from_ms, query.to_ms)?;
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(50).clamp(1, MAX_PAGE_SIZE);
    let offset = (page - 1).saturating_mul(page_size);
    let severity = bounded_text(query.severity, 32);
    let component = bounded_text(query.component, 64);
    let category = bounded_text(query.category, 64);
    let tool = bounded_text(query.tool, 128);
    let task_id = bounded_text(query.task_id, 256);
    let search = bounded_text(query.q, 200);
    let (events, total) = crate::operational_telemetry::query_events(
        state.repository.pool(),
        EventQuery {
            from_ms,
            to_ms,
            severity: severity.as_deref(),
            component: component.as_deref(),
            category: category.as_deref(),
            tool: tool.as_deref(),
            task_id: task_id.as_deref(),
            search: search.as_deref(),
            limit: page_size,
            offset,
        },
    )
    .await
    .map_err(db_problem)?;
    let items = events
        .into_iter()
        .map(|event| event_json(event))
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "items": items,
        "total": total,
        "page": page,
        "pageSize": page_size,
        "fromMs": from_ms,
        "toMs": to_ms,
        "from": iso_ms(from_ms),
        "to": iso_ms(to_ms),
        "droppedByQueue": state.operational_telemetry.dropped(),
    })))
}

fn event_json(event: StoredTelemetryEvent) -> Value {
    let occurred_at = iso_ms(event.occurred_at_ms);
    let mut value = serde_json::to_value(event).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("occurredAt".to_owned(), Value::String(occurred_at));
    }
    value
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "diagnostics_profiler_tests.rs"]
mod profiler_tests;
