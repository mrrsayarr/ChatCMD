use std::sync::Arc;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

use super::Problem;
use crate::websocket::AppState;

const MAX_PAGE_SIZE: i64 = 25;
const MAX_RANGE_MS: i64 = 366 * 24 * 60 * 60 * 1_000;
const DEFAULT_RANGE_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
const MAX_EVENTS_PER_RUN: i64 = 250;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TimelineQuery {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    parent_task_id: Option<String>,
    child_task_id: Option<String>,
    worker_id: Option<String>,
    execution_mode: Option<String>,
    category: Option<String>,
    page: Option<i64>,
    page_size: Option<i64>,
}

pub(super) async fn diagnostics_timeline(
    State(state): State<Arc<AppState>>,
    Query(query): Query<TimelineQuery>,
) -> Result<Json<Value>, Problem> {
    let now = crate::operational_telemetry::now_ms();
    let to_ms = query.to_ms.unwrap_or(now);
    let from_ms = query
        .from_ms
        .unwrap_or_else(|| to_ms.saturating_sub(DEFAULT_RANGE_MS));
    if from_ms >= to_ms || to_ms.saturating_sub(from_ms) > MAX_RANGE_MS {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "Invalid time range",
            "fromMs must be earlier than toMs and the range cannot exceed 366 days.",
        ));
    }
    let page = query.page.unwrap_or(1).clamp(1, i64::MAX / MAX_PAGE_SIZE);
    let page_size = query
        .page_size
        .unwrap_or(MAX_PAGE_SIZE)
        .clamp(1, MAX_PAGE_SIZE);
    let parent = bounded(query.parent_task_id, 256);
    let child = bounded(query.child_task_id, 256);
    let worker = bounded(query.worker_id, 128);
    let mode = bounded(query.execution_mode, 32);
    let category = bounded(query.category, 64);
    let offset = (page - 1).saturating_mul(page_size);

    let source = "subagent_runs r LEFT JOIN timeline_events d ON d.event_id='subagent-dispatch:'||r.id AND d.task_id=r.child_task_id";
    let route = "COALESCE(json_extract(d.payload_json,'$.dispatchRoute'),CASE WHEN r.fallback_attempts>0 THEN 'extensionFallback' END)";
    let filter = format!(
        "r.created_at_ms>=? AND r.created_at_ms<? AND (? IS NULL OR r.parent_task_id=?) AND (? IS NULL OR r.child_task_id=?) AND (? IS NULL OR r.worker_id=?) AND (? IS NULL OR {route}=?) AND (? IS NULL OR EXISTS (SELECT 1 FROM telemetry_events tc WHERE tc.task_id=r.child_task_id AND tc.occurred_at_ms>=r.created_at_ms AND tc.occurred_at_ms<? AND tc.category=?))"
    );
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {source} WHERE {filter}"))
        .bind(from_ms)
        .bind(to_ms)
        .bind(&parent)
        .bind(&parent)
        .bind(&child)
        .bind(&child)
        .bind(&worker)
        .bind(&worker)
        .bind(&mode)
        .bind(&mode)
        .bind(&category)
        .bind(to_ms)
        .bind(&category)
        .fetch_one(state.repository.pool())
        .await
        .map_err(super::db_problem)?;
    let runs = sqlx::query(&format!("SELECT r.id,r.parent_task_id,r.parent_turn_id,r.child_task_id,r.worker_id,r.status,r.attempt,json_extract(d.payload_json,'$.connectedAppConfigured') AS app_configured,{route} AS execution_mode FROM {source} WHERE {filter} ORDER BY r.created_at_ms DESC,r.id LIMIT ? OFFSET ?"))
        .bind(from_ms).bind(to_ms).bind(&parent).bind(&parent).bind(&child).bind(&child)
        .bind(&worker).bind(&worker).bind(&mode).bind(&mode).bind(&category).bind(to_ms).bind(&category)
        .bind(page_size).bind(offset).fetch_all(state.repository.pool()).await.map_err(super::db_problem)?;
    let mut items = Vec::with_capacity(runs.len());
    for run in runs {
        let id: String = run.try_get("id").map_err(super::db_problem)?;
        let run_parent: String = run.try_get("parent_task_id").map_err(super::db_problem)?;
        let run_child: Option<String> = run.try_get("child_task_id").map_err(super::db_problem)?;
        let mut events = load_events(state.repository.pool(), &id, from_ms, to_ms).await?;
        let truncated = events.len() as i64 > MAX_EVENTS_PER_RUN;
        events.truncate(MAX_EVENTS_PER_RUN as usize);
        items.push(json!({
            "subagentId": id,
            "parentTaskId": run_parent,
            "parentTurnId": run.try_get::<String,_>("parent_turn_id").map_err(super::db_problem)?,
            "childTaskId": run_child,
            "workerId": run.try_get::<Option<String>,_>("worker_id").map_err(super::db_problem)?,
            "connectedAppConfigured": run.try_get::<Option<bool>,_>("app_configured").map_err(super::db_problem)?,
            "executionMode": run.try_get::<Option<String>,_>("execution_mode").map_err(super::db_problem)?,
            "status": run.try_get::<String,_>("status").map_err(super::db_problem)?,
            "attempt": run.try_get::<i64,_>("attempt").map_err(super::db_problem)?,
            "events": events,
            "truncated": truncated
        }));
    }
    Ok(Json(
        json!({"items":items,"total":total,"page":page,"pageSize":page_size}),
    ))
}

fn bounded(value: Option<String>, max: usize) -> Option<String> {
    value
        .map(|s| s.trim().chars().take(max).collect::<String>())
        .filter(|s| !s.is_empty())
}

async fn load_events(
    pool: &sqlx::SqlitePool,
    run_id: &str,
    from: i64,
    to: i64,
) -> Result<Vec<Value>, Problem> {
    // Never attach every event of a shared parent to each sibling. Only show a
    // same-turn wait after this child's terminal time, with no claim of causality.
    let sql = r#"
    WITH run AS (SELECT * FROM subagent_runs WHERE id=?1),
    facts AS (
      SELECT t.created_at_ms at_ms, t.kind, t.actor, t.turn_id, t.event_id,
        json_extract(t.payload_json,'$.tool') tool,
        json_extract(t.payload_json,'$.status') status,
        json_extract(t.payload_json,'$.requestId') request_id,
        json_extract(t.payload_json,'$.dispatchRoute') route,
        json_extract(t.payload_json,'$.recoveredFromBrowser') recovered
      FROM run r JOIN timeline_events t ON t.task_id=r.child_task_id
      WHERE t.created_at_ms>=r.created_at_ms AND t.created_at_ms<?3
        AND t.kind IN ('tool_call','tool_result','status')
    ), events(at_ms,stage,request_id,tool,category,error_code,turn_id,sort_key,tab_id) AS (
      SELECT p.created_at_ms,'parent_created',NULL,NULL,NULL,NULL,NULL,'01',NULL
        FROM run r JOIN tasks p ON p.id=r.parent_task_id
      UNION ALL SELECT created_at_ms,'child_reserved',NULL,NULL,NULL,NULL,NULL,'02',NULL FROM run
      UNION ALL SELECT started_at_ms,'worker_claimed',NULL,NULL,NULL,NULL,NULL,'04',NULL FROM run WHERE worker_id IS NOT NULL
      UNION ALL SELECT completed_at_ms,'child_'||status,NULL,NULL,NULL,NULL,NULL,'90',NULL FROM run
        WHERE status IN ('completed','failed','stopped','timedOut')
      UNION ALL SELECT at_ms,CASE
        WHEN kind='tool_call' AND status='started' THEN 'tool_started'
        WHEN kind='tool_call' AND status='pending_approval' THEN 'approval_pending'
        WHEN kind='tool_result' AND tool='agent_user_message' AND status='succeeded' THEN 'mcp_synced'
        WHEN kind='status' AND actor='assistant' AND tool='agent_turn_complete' AND status='completed' THEN 'finalizer_received'
        WHEN kind='status' AND actor='assistant' AND recovered=1 AND status='completed' THEN 'browser_final'
        WHEN actor='system' AND status='subagent_dispatch' AND route='extensionFallback' THEN 'browser_queued'
        WHEN actor='system' AND status='subagent_dispatch' AND route IN ('samplingText','samplingTools') THEN 'dispatch_recorded'
        WHEN actor='system' AND status IN ('awaiting_mcp_sync','finalization_pending') THEN status
        END,request_id,tool,NULL,NULL,turn_id,'05'||event_id,NULL FROM facts
      UNION ALL SELECT e.occurred_at_ms,CASE WHEN e.operation='browser_tab_assigned' THEN 'browser_tab_assigned'
        WHEN e.operation='app_picker_confirmation' THEN 'picker_confirmed'
        WHEN e.operation='app_picker_failure' THEN 'picker_failed'
        WHEN e.kind='diagnostic' THEN 'diagnostic' ELSE 'tool_'||e.outcome END,
        e.request_id,e.tool_name,e.category,e.error_code,e.turn_id,'06'||e.event_id,
        CASE WHEN e.operation='browser_tab_assigned' THEN json_extract(e.details_json,'$.tabId') END
        FROM run r JOIN telemetry_events e ON e.task_id=r.child_task_id
        WHERE e.occurred_at_ms>=r.created_at_ms AND e.occurred_at_ms<?3
      UNION ALL SELECT e.occurred_at_ms,'parent_wait_returned',e.request_id,e.tool_name,NULL,NULL,e.turn_id,'99'||e.event_id,NULL
        FROM run r JOIN telemetry_events e ON e.task_id=r.parent_task_id AND e.turn_id=r.parent_turn_id
        WHERE e.tool_name='agent_subagent_wait' AND e.outcome='success' AND e.occurred_at_ms>=r.completed_at_ms
          AND e.occurred_at_ms<?3
    )
    SELECT * FROM events WHERE stage IS NOT NULL AND at_ms>=?2 AND at_ms<?3
    ORDER BY at_ms,sort_key LIMIT ?4"#;
    let rows = sqlx::query(sql)
        .bind(run_id)
        .bind(from)
        .bind(to)
        .bind(MAX_EVENTS_PER_RUN + 1)
        .fetch_all(pool)
        .await
        .map_err(super::db_problem)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut event =
                json!({"atMs":row.get::<i64,_>("at_ms"),"stage":row.get::<String,_>("stage")});
            if let Ok(Some(tab)) = row.try_get::<Option<i64>, _>("tab_id") {
                event["tabId"] = json!(tab);
            }
            for key in ["request_id", "tool", "category", "error_code", "turn_id"] {
                if let Ok(Some(value)) = row.try_get::<Option<String>, _>(key) {
                    let output = match key {
                        "request_id" => "requestId",
                        "error_code" => "errorCode",
                        "turn_id" => "turnId",
                        _ => key,
                    };
                    event[output] = json!(value);
                }
            }
            event
        })
        .collect())
}

#[cfg(test)]
#[path = "diagnostics_timeline_tests.rs"]
mod tests;

pub(super) fn record_tab(
    state: &AppState,
    run: &str,
    child: Option<String>,
    attempt: i64,
    tab: Option<u32>,
) {
    use crate::operational_telemetry::{TelemetryRecord, now_ms, stable_event_id};
    let (Some(tab), Some(child)) = (tab, child) else {
        return;
    };
    state.operational_telemetry.record(TelemetryRecord {
        event_id: stable_event_id("diag", &format!("browser-tab:{run}:{attempt}:{tab}")),
        occurred_at_ms: now_ms(),
        kind: "diagnostic",
        severity: "info",
        component: "extension",
        operation: "browser_tab_assigned".into(),
        tool_name: None,
        category: Some("BROWSER_EXTENSION"),
        error_code: None,
        outcome: "reported",
        duration_ms: None,
        task_id: Some(child),
        turn_id: None,
        request_id: Some(format!("subagent:{run}:{attempt}")),
        agent_id: None,
        execution_route: Some("extensionFallback".into()),
        retryable: None,
        message: None,
        details: Some(json!({"tabId":tab,"attempt":attempt,"subagentId":run})),
    });
}

pub(super) fn record_picker_failure(
    state: &AppState,
    run: &str,
    child: &str,
    attempt: i64,
    code: &'static str,
) {
    use crate::operational_telemetry::{TelemetryRecord, now_ms, stable_event_id};
    state.operational_telemetry.record(TelemetryRecord {
        event_id: stable_event_id("diag", &format!("picker-failure:{run}:{attempt}")),
        occurred_at_ms: now_ms(),
        kind: "diagnostic",
        severity: "warning",
        component: "extension",
        operation: "app_picker_failure".into(),
        tool_name: None,
        category: Some("CHATCMD_APP_PICKER"),
        error_code: Some(code.to_owned()),
        outcome: "failure",
        duration_ms: None,
        task_id: Some(child.to_owned()),
        turn_id: None,
        request_id: Some(format!("subagent:{run}:{attempt}")),
        agent_id: None,
        execution_route: Some("extensionFallback".into()),
        retryable: Some(false),
        message: None,
        details: Some(json!({"attempt":attempt,"subagentId":run})),
    });
}

pub(super) fn record_picker_confirmation(
    state: &AppState,
    run: &str,
    child: Option<&str>,
    configured_app: Option<&str>,
    attempt: i64,
    connected_app: Option<&str>,
    selected_connected_app: Option<&str>,
    selected_app_id: Option<&str>,
    submitted: Option<bool>,
) {
    use crate::operational_telemetry::{TelemetryRecord, now_ms, stable_event_id};
    let Some(child) = child else {
        return;
    };
    let Some(configured_app) = configured_app.filter(|value| !value.trim().is_empty()) else {
        return;
    };
    let Some(expected_id) =
        crate::runtime_host::subagent_fallback::connected_app_id(Some(configured_app))
    else {
        return;
    };
    if selected_app_id != Some(expected_id.as_str())
        || submitted != Some(true)
        || connected_app != Some(configured_app)
        || selected_connected_app != Some(configured_app)
    {
        return;
    }
    state.operational_telemetry.record(TelemetryRecord {
        event_id: stable_event_id("diag", &format!("picker-confirmation:{run}:{attempt}")),
        occurred_at_ms: now_ms(),
        kind: "diagnostic",
        severity: "info",
        component: "extension",
        operation: "app_picker_confirmation".into(),
        tool_name: None,
        category: Some("CHATCMD_APP_PICKER"),
        error_code: None,
        outcome: "confirmed",
        duration_ms: None,
        task_id: Some(child.to_owned()),
        turn_id: None,
        request_id: Some(format!("subagent:{run}:{attempt}")),
        agent_id: None,
        execution_route: Some("extensionFallback".into()),
        retryable: Some(false),
        message: None,
        details: Some(json!({
            "attempt":attempt,
            "subagentId":run,
            "submitted":true
        })),
    });
}
