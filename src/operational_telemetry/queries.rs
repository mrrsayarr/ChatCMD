use super::{sanitize_details, sanitize_message};
use serde::Serialize;
use serde_json::Value;
use sqlx::{QueryBuilder, Row as _, Sqlite, SqlitePool};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredTelemetryEvent {
    pub(crate) event_id: String,
    pub(crate) occurred_at_ms: i64,
    pub(crate) kind: String,
    pub(crate) severity: String,
    pub(crate) component: String,
    pub(crate) operation: String,
    pub(crate) tool_name: Option<String>,
    pub(crate) category: Option<String>,
    pub(crate) error_code: Option<String>,
    pub(crate) outcome: String,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) task_id: Option<String>,
    pub(crate) turn_id: Option<String>,
    pub(crate) request_id: Option<String>,
    pub(crate) agent_id: Option<String>,
    pub(crate) execution_route: Option<String>,
    pub(crate) retryable: Option<bool>,
    pub(crate) origin: String,
    pub(crate) message: Option<String>,
    pub(crate) details: Option<Value>,
    pub(crate) provenance: String,
}

pub(crate) struct EventQuery<'a> {
    pub(crate) from_ms: i64,
    pub(crate) to_ms: i64,
    pub(crate) severity: Option<&'a str>,
    pub(crate) component: Option<&'a str>,
    pub(crate) category: Option<&'a str>,
    pub(crate) tool: Option<&'a str>,
    pub(crate) task_id: Option<&'a str>,
    pub(crate) search: Option<&'a str>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
}

fn push_event_filters<'a>(builder: &mut QueryBuilder<'a, Sqlite>, query: &EventQuery<'a>) {
    builder
        .push(" WHERE occurred_at_ms >= ")
        .push_bind(query.from_ms)
        .push(" AND occurred_at_ms < ")
        .push_bind(query.to_ms);
    if query.severity == Some("issues") {
        builder.push(" AND severity<>'info'");
    } else if let Some(severity) = query.severity {
        builder.push(" AND severity = ").push_bind(severity);
    }
    if let Some(component) = query.component {
        builder.push(" AND component = ").push_bind(component);
    }
    if let Some(category) = query.category {
        builder.push(" AND category = ").push_bind(category);
    }
    if let Some(tool) = query.tool {
        builder.push(" AND tool_name = ").push_bind(tool);
    }
    if let Some(task_id) = query.task_id {
        builder.push(" AND task_id = ").push_bind(task_id);
    }
    if let Some(search) = query.search {
        builder
            .push(" AND (instr(lower(COALESCE(message,'')), lower(")
            .push_bind(search)
            .push(")) > 0 OR instr(lower(operation), lower(")
            .push_bind(search)
            .push(")) > 0 OR instr(lower(COALESCE(error_code,'')),lower(")
            .push_bind(search)
            .push(")) > 0 OR instr(lower(COALESCE(request_id,'')),lower(")
            .push_bind(search)
            .push(")) > 0)");
    }
}

pub(crate) async fn query_events(
    pool: &SqlitePool,
    query: EventQuery<'_>,
) -> Result<(Vec<StoredTelemetryEvent>, i64), sqlx::Error> {
    let mut count_builder = QueryBuilder::new("SELECT COUNT(*) FROM telemetry_events");
    push_event_filters(&mut count_builder, &query);
    let total: i64 = count_builder.build_query_scalar().fetch_one(pool).await?;

    let mut builder = QueryBuilder::new(
        "SELECT event_id,occurred_at_ms,kind,severity,component,operation,tool_name,category,error_code,outcome,duration_ms,task_id,turn_id,request_id,agent_id,execution_route,retryable,origin,message,details_json,provenance FROM telemetry_events",
    );
    push_event_filters(&mut builder, &query);
    builder
        .push(" ORDER BY occurred_at_ms DESC,event_id DESC LIMIT ")
        .push_bind(query.limit)
        .push(" OFFSET ")
        .push_bind(query.offset);
    let rows = builder.build().fetch_all(pool).await?;
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let message: Option<String> = row.try_get("message")?;
        let details: Option<String> = row.try_get("details_json")?;
        items.push(StoredTelemetryEvent {
            event_id: row.try_get("event_id")?,
            occurred_at_ms: row.try_get("occurred_at_ms")?,
            kind: row.try_get("kind")?,
            severity: row.try_get("severity")?,
            component: row.try_get("component")?,
            operation: row.try_get("operation")?,
            tool_name: row.try_get("tool_name")?,
            category: row.try_get("category")?,
            error_code: row.try_get("error_code")?,
            outcome: row.try_get("outcome")?,
            duration_ms: row.try_get("duration_ms")?,
            task_id: row.try_get("task_id")?,
            turn_id: row.try_get("turn_id")?,
            request_id: row.try_get("request_id")?,
            agent_id: row.try_get("agent_id")?,
            execution_route: row.try_get("execution_route")?,
            retryable: row
                .try_get::<Option<i64>, _>("retryable")?
                .map(|value| value != 0),
            origin: row.try_get("origin")?,
            message: message.as_deref().and_then(sanitize_message),
            details: details
                .as_deref()
                .and_then(|value| serde_json::from_str::<Value>(value).ok())
                .and_then(|value| sanitize_details(&value)),
            provenance: row.try_get("provenance")?,
        });
    }
    Ok((items, total))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SummaryTotals {
    pub(crate) calls: i64,
    pub(crate) success: i64,
    pub(crate) failure: i64,
    pub(crate) timeout: i64,
    pub(crate) cancelled: i64,
    pub(crate) average_duration_ms: i64,
    pub(crate) max_duration_ms: i64,
    pub(crate) error_rate: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolSummary {
    pub(crate) tool: String,
    pub(crate) calls: i64,
    pub(crate) success: i64,
    pub(crate) failure: i64,
    pub(crate) timeout: i64,
    pub(crate) cancelled: i64,
    pub(crate) average_duration_ms: i64,
    pub(crate) max_duration_ms: i64,
    pub(crate) median_ms: Option<f64>,
    pub(crate) error_category: Option<String>,
    pub(crate) p50_ms: Option<i64>,
    pub(crate) p95_ms: Option<i64>,
    pub(crate) samples: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DailyPoint {
    pub(crate) date: String,
    pub(crate) calls: i64,
    pub(crate) success: i64,
    pub(crate) failure: i64,
    pub(crate) timeout: i64,
    pub(crate) cancelled: i64,
    pub(crate) average_duration_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiagnosticSummary {
    pub(crate) total: i64,
    pub(crate) by_severity: Vec<CountBucket>,
    pub(crate) by_category: Vec<CountBucket>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CountBucket {
    pub(crate) key: String,
    pub(crate) count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TelemetrySummary {
    pub(crate) from_ms: i64,
    pub(crate) to_ms: i64,
    pub(crate) totals: SummaryTotals,
    pub(crate) tools: Vec<ToolSummary>,
    pub(crate) daily: Vec<DailyPoint>,
    pub(crate) diagnostics: DiagnosticSummary,
}

const MINIMUM_PERCENTILE_SAMPLES: i64 = 20;

pub(crate) async fn query_summary(
    pool: &SqlitePool,
    from_ms: i64,
    to_ms: i64,
) -> Result<TelemetrySummary, sqlx::Error> {
    let totals = sqlx::query(
        "SELECT COUNT(*) calls,COALESCE(SUM(CASE WHEN outcome='success' THEN 1 ELSE 0 END),0) success,COALESCE(SUM(CASE WHEN outcome='failure' THEN 1 ELSE 0 END),0) failure,COALESCE(SUM(CASE WHEN outcome='timeout' THEN 1 ELSE 0 END),0) timeout,COALESCE(SUM(CASE WHEN outcome='cancelled' THEN 1 ELSE 0 END),0) cancelled,COALESCE(CAST(AVG(duration_ms) AS INTEGER),0) average_duration_ms,COALESCE(MAX(duration_ms),0) max_duration_ms FROM telemetry_events WHERE kind='tool_call' AND occurred_at_ms>=? AND occurred_at_ms<?",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_one(pool)
    .await?;
    let calls: i64 = totals.try_get("calls")?;
    let failure: i64 = totals.try_get("failure")?;
    let timeout: i64 = totals.try_get("timeout")?;
    let totals = SummaryTotals {
        calls,
        success: totals.try_get("success")?,
        failure,
        timeout,
        cancelled: totals.try_get("cancelled")?,
        average_duration_ms: totals.try_get("average_duration_ms")?,
        max_duration_ms: totals.try_get("max_duration_ms")?,
        error_rate: if calls > 0 {
            (failure.saturating_add(timeout)) as f64 / calls as f64
        } else {
            0.0
        },
    };

    // Rank measured durations once across tools. Null durations count as calls only.
    let tool_rows = sqlx::query(
        "WITH calls AS (
            SELECT COALESCE(tool_name,'unknown') tool,outcome,duration_ms,category
            FROM telemetry_events WHERE kind='tool_call' AND occurred_at_ms>=? AND occurred_at_ms<?
        ), ranked AS (
            SELECT *,ROW_NUMBER() OVER (PARTITION BY tool ORDER BY duration_ms IS NULL,duration_ms) rn,
              COUNT(duration_ms) OVER (PARTITION BY tool) n FROM calls
        ), categories AS (
            SELECT tool, category, ROW_NUMBER() OVER (PARTITION BY tool ORDER BY COUNT(*) DESC,category) rank
            FROM calls WHERE category IS NOT NULL AND outcome IN ('failure','timeout') GROUP BY tool,category
        )
        SELECT r.tool,COUNT(*) calls,SUM(outcome='success') success,SUM(outcome='failure') failure,
          SUM(outcome='timeout') timeout,SUM(outcome='cancelled') cancelled,MAX(n) samples,
          COALESCE(CAST(AVG(duration_ms) AS INTEGER),0) average_duration_ms,COALESCE(MAX(duration_ms),0) max_duration_ms,
          AVG(CASE WHEN rn IN ((n+1)/2,(n+2)/2) THEN duration_ms END) median,
          MAX(CASE WHEN rn=(n+1)/2 THEN duration_ms END) p50,
          MAX(CASE WHEN rn=(n*95+99)/100 THEN duration_ms END) p95,MAX(c.category) error_category
        FROM ranked r LEFT JOIN categories c ON c.tool=r.tool AND c.rank=1
        GROUP BY r.tool ORDER BY calls DESC,r.tool"
    ).bind(from_ms).bind(to_ms).fetch_all(pool).await?;
    let mut tools = Vec::with_capacity(tool_rows.len());
    for row in tool_rows {
        let tool = row.try_get("tool")?;
        let samples: i64 = row.try_get("samples")?;
        let (p50, p95) = if samples >= MINIMUM_PERCENTILE_SAMPLES {
            (row.try_get("p50")?, row.try_get("p95")?)
        } else {
            (None, None)
        };
        tools.push(ToolSummary {
            tool,
            calls: row.try_get("calls")?,
            median_ms: row.try_get("median")?,
            error_category: row.try_get("error_category")?,
            success: row.try_get("success")?,
            failure: row.try_get("failure")?,
            timeout: row.try_get("timeout")?,
            cancelled: row.try_get("cancelled")?,
            average_duration_ms: row.try_get("average_duration_ms")?,
            max_duration_ms: row.try_get("max_duration_ms")?,
            p50_ms: p50,
            p95_ms: p95,
            samples,
        });
    }

    let daily_rows = sqlx::query(
        "SELECT date(occurred_at_ms/1000,'unixepoch') day,COUNT(*) calls,COALESCE(SUM(CASE WHEN outcome='success' THEN 1 ELSE 0 END),0) success,COALESCE(SUM(CASE WHEN outcome='failure' THEN 1 ELSE 0 END),0) failure,COALESCE(SUM(CASE WHEN outcome='timeout' THEN 1 ELSE 0 END),0) timeout,COALESCE(SUM(CASE WHEN outcome='cancelled' THEN 1 ELSE 0 END),0) cancelled,COALESCE(CAST(AVG(duration_ms) AS INTEGER),0) average_duration_ms FROM telemetry_events WHERE kind='tool_call' AND occurred_at_ms>=? AND occurred_at_ms<? GROUP BY day ORDER BY day",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(pool)
    .await?;
    let daily = daily_rows
        .into_iter()
        .map(|row| {
            Ok(DailyPoint {
                date: row.try_get("day")?,
                calls: row.try_get("calls")?,
                success: row.try_get("success")?,
                failure: row.try_get("failure")?,
                timeout: row.try_get("timeout")?,
                cancelled: row.try_get("cancelled")?,
                average_duration_ms: row.try_get("average_duration_ms")?,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;

    let diagnostic_total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM telemetry_events WHERE severity<>'info' AND occurred_at_ms>=? AND occurred_at_ms<?",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_one(pool)
    .await?;
    let severity_rows = sqlx::query(
        "SELECT severity key,COUNT(*) count FROM telemetry_events WHERE severity<>'info' AND occurred_at_ms>=? AND occurred_at_ms<? GROUP BY severity ORDER BY count DESC",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(pool)
    .await?;
    let category_rows = sqlx::query(
        "SELECT COALESCE(category,'UNKNOWN') key,COUNT(*) count FROM telemetry_events WHERE severity<>'info' AND occurred_at_ms>=? AND occurred_at_ms<? GROUP BY key ORDER BY count DESC",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(pool)
    .await?;
    let buckets = |rows: Vec<sqlx::sqlite::SqliteRow>| -> Result<Vec<CountBucket>, sqlx::Error> {
        rows.into_iter()
            .map(|row| {
                Ok(CountBucket {
                    key: row.try_get("key")?,
                    count: row.try_get("count")?,
                })
            })
            .collect()
    };

    Ok(TelemetrySummary {
        from_ms,
        to_ms,
        totals,
        tools,
        daily,
        diagnostics: DiagnosticSummary {
            total: diagnostic_total,
            by_severity: buckets(severity_rows)?,
            by_category: buckets(category_rows)?,
        },
    })
}
