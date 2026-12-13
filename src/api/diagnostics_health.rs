use super::Problem;
use super::telemetry::{RangeQuery, bounded_range};
use crate::websocket::AppState;
use axum::{
    Json,
    extract::{Query, State},
};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) async fn diagnostics_health(
    State(state): State<Arc<AppState>>,
    Query(range): Query<RangeQuery>,
) -> Result<Json<Value>, Problem> {
    let (from, to) = bounded_range(range.from_ms, range.to_ms)?;
    let pool = state.repository.pool();
    // A missing measurement is distinct from an observed zero. Do not send a
    // test tool call, mint a token, or read conversation bodies during probes.
    let version =
        sqlx::query_scalar::<_, i64>("SELECT version FROM schema_version WHERE singleton_id=1")
            .fetch_one(pool)
            .await
            .ok();
    let sqlite = sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
        .fetch_one(pool)
        .await
        .ok();
    let catalog = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tools WHERE enabled=1")
        .fetch_one(pool)
        .await
        .ok();
    let active = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tasks WHERE status='running'")
        .fetch_one(pool)
        .await
        .ok();
    let pending =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM subagent_runs WHERE status='pending'")
            .fetch_one(pool)
            .await
            .ok();
    let failed = sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM subagent_runs WHERE status IN ('failed','timedOut') AND completed_at_ms>=? AND completed_at_ms<?")
        .bind(from).bind(to).fetch_one(pool).await.ok();
    let finalizers = sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM telemetry_events WHERE occurred_at_ms>=? AND occurred_at_ms<? AND (error_code='finalizer_timeout' OR (kind='tool_call' AND tool_name='agent_turn_complete' AND outcome IN ('failure','timeout')))")
        .bind(from).bind(to).fetch_one(pool).await.ok();
    let enabled = sqlx::query_scalar::<_, String>(
        "SELECT value_json FROM settings WHERE key='ui_subagentConcurrency'",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .map(|v| v.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) > 0);
    let dropped = state.operational_telemetry.dropped();
    let expected = chatcmd_storage::CURRENT_SCHEMA_VERSION;
    let checks = json!({
        "http":"Healthy",
        "sqlite":if sqlite.is_some() {"Healthy"} else {"Unavailable"},
        "schema":match version {Some(v) if v==expected=>"Healthy",Some(_)=>"Degraded",None=>"Unavailable"},
        "catalog":match catalog {Some(0)=>"Not Configured",Some(_)=>"Healthy",None=>"Unavailable"},
        "workers":match (pending,enabled) { (None,_)|(_,None)=>"Unknown",(Some(n),Some(false)) if n>0=>"Degraded",(_,Some(false))=>"Not Configured",(Some(0),_)=>"Healthy",_=>"Unknown" },
        "finalizers":match finalizers {None=>"Unknown",Some(0)=>"Healthy",_=>"Degraded"},
        "storage":if finalizers.is_none() {"Unavailable"} else if dropped>0 {"Degraded"} else {"Healthy"},
        "mcp":"Unknown"
    });
    Ok(Json(json!({
        "checkedAtMs":crate::operational_telemetry::now_ms(),
        "version":crate::version::app_version(),"platform":std::env::consts::OS,
        "sqliteVersion":sqlite,"schemaVersion":version,"expectedSchema":expected,
        "catalogCount":catalog,"activeTasks":active,"pendingSubagents":pending,
        "failedSubagents":failed,"finalizerFailures":finalizers,"dropped":dropped,"checks":checks
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime_host::user_message_tests::test_host;

    #[tokio::test]
    async fn read_only_checks_report_only_in_range_failures() {
        let (host, _, dir) = test_host().await;
        let state = Arc::new(host.test_app_state(dir.path().display().to_string()));
        let pool = state.repository.pool();
        let check = || {
            diagnostics_health(
                State(state.clone()),
                Query(RangeQuery {
                    from_ms: Some(1),
                    to_ms: Some(100),
                }),
            )
        };
        let empty = check().await.unwrap().0;
        assert_eq!(empty["checks"]["schema"], "Healthy");
        assert_eq!(empty["checks"]["mcp"], "Unknown");
        assert_eq!(empty["pendingSubagents"], 0);
        assert_eq!(empty["finalizerFailures"], 0);
        for time in [1, 100] {
            sqlx::query("INSERT INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,error_code,outcome) VALUES(?,?,'diagnostic','warning','runtime','watchdog','finalizer_timeout','interrupted')")
                .bind(time.to_string()).bind(time).execute(pool).await.unwrap();
        }
        let result = check().await.unwrap().0;
        assert_eq!(result["checks"]["finalizers"], "Degraded");
        assert_eq!(result["finalizerFailures"], 1);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tasks")
                .fetch_one(pool)
                .await
                .unwrap(),
            0
        );
    }
}
