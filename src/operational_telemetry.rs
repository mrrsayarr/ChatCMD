//! Bounded, local-only operational telemetry persistence.
//!
//! Records are sanitized before they enter the queue. The writer batches
//! inserts and never fails an MCP tool call: a full queue or a database error
//! only increments a dropped/error counter or emits a local warning.

use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::Serialize;
use serde_json::Value;
use sqlx::{QueryBuilder, Row as _, Sqlite, SqlitePool};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const QUEUE_CAPACITY: usize = 512;
const BATCH_LIMIT: usize = 256;
const RETENTION_SECONDS_DEFAULT: i64 = 30 * 24 * 60 * 60;
const MAX_EVENTS_DEFAULT: i64 = 200_000;
const CLEANUP_BATCH: i64 = 500;
const MAX_MESSAGE_BYTES: usize = 1_024;
const MAX_DETAILS_BYTES: usize = 4_096;

#[derive(Debug, Clone)]
pub(crate) struct TelemetryRecord {
    pub(crate) event_id: String,
    pub(crate) occurred_at_ms: i64,
    pub(crate) kind: &'static str,
    pub(crate) severity: &'static str,
    pub(crate) component: &'static str,
    pub(crate) operation: String,
    pub(crate) tool_name: Option<String>,
    pub(crate) category: Option<&'static str>,
    pub(crate) error_code: Option<String>,
    pub(crate) outcome: &'static str,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) task_id: Option<String>,
    pub(crate) turn_id: Option<String>,
    pub(crate) request_id: Option<String>,
    pub(crate) agent_id: Option<String>,
    pub(crate) execution_route: Option<String>,
    pub(crate) retryable: Option<bool>,
    pub(crate) message: Option<String>,
    pub(crate) details: Option<Value>,
}

enum TelemetryMessage {
    Record(Box<TelemetryRecord>),
    #[allow(dead_code)]
    Flush(oneshot::Sender<()>),
}

pub(crate) struct DiagnosticEvent<'a> {
    pub(crate) event_key: &'a str,
    pub(crate) category: &'static str,
    pub(crate) severity: &'static str,
    pub(crate) component: &'static str,
    pub(crate) operation: &'a str,
    pub(crate) error_code: Option<&'a str>,
    pub(crate) outcome: &'static str,
    pub(crate) message: &'a str,
    pub(crate) task_id: Option<&'a str>,
    pub(crate) turn_id: Option<&'a str>,
    pub(crate) request_id: Option<&'a str>,
    pub(crate) agent_id: Option<&'a str>,
    pub(crate) execution_route: Option<&'a str>,
    pub(crate) retryable: Option<bool>,
    pub(crate) details: Option<Value>,
}

#[derive(Clone)]
pub(crate) struct OperationalTelemetryStore {
    sender: mpsc::Sender<TelemetryMessage>,
    receiver: Arc<Mutex<Option<mpsc::Receiver<TelemetryMessage>>>>,
    dropped: Arc<AtomicU64>,
}

impl OperationalTelemetryStore {
    pub(crate) fn new() -> Self {
        let (sender, receiver) = mpsc::channel(QUEUE_CAPACITY);
        Self {
            sender,
            receiver: Arc::new(Mutex::new(Some(receiver))),
            dropped: Arc::new(AtomicU64::new(0)),
        }
    }

    pub(crate) fn record(&self, record: TelemetryRecord) {
        if self
            .sender
            .try_send(TelemetryMessage::Record(Box::new(record)))
            .is_err()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub(crate) fn start_writer(
        &self,
        pool: SqlitePool,
        retention: TelemetryRetention,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let receiver = self.receiver.lock().ok()?.take()?;
        Some(tokio::spawn(writer_loop(pool, receiver, retention)))
    }

    #[cfg(test)]
    pub(crate) async fn flush(&self) {
        let (sender, receiver) = oneshot::channel();
        if self
            .sender
            .send(TelemetryMessage::Flush(sender))
            .await
            .is_ok()
        {
            let _ = receiver.await;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TelemetryRetention {
    pub(crate) days: i64,
    pub(crate) max_events: i64,
}

impl TelemetryRetention {
    pub(crate) fn from_env() -> Self {
        let days = std::env::var("CHATCMD_TELEMETRY_RETENTION_DAYS")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(30)
            .clamp(1, 3_650);
        let max_events = std::env::var("CHATCMD_TELEMETRY_MAX_EVENTS")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(MAX_EVENTS_DEFAULT)
            .clamp(1_000, 10_000_000);
        Self { days, max_events }
    }
}

async fn writer_loop(
    pool: SqlitePool,
    mut receiver: mpsc::Receiver<TelemetryMessage>,
    retention: TelemetryRetention,
) {
    cleanup(&pool, retention).await;
    let mut interval = tokio::time::interval(Duration::from_secs(60 * 60));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    interval.tick().await;
    loop {
        tokio::select! {
            message = receiver.recv() => match message {
                Some(TelemetryMessage::Record(record)) => {
                    let mut batch = vec![*record];
                    let mut flush = None;
                    while batch.len() < BATCH_LIMIT {
                        match receiver.try_recv() {
                            Ok(TelemetryMessage::Record(record)) => batch.push(*record),
                            Ok(TelemetryMessage::Flush(reply)) => { flush = Some(reply); break; }
                            Err(_) => break,
                        }
                    }
                    write_batch(&pool, &batch).await;
                    if let Some(reply) = flush { let _ = reply.send(()); }
                }
                Some(TelemetryMessage::Flush(reply)) => { let _ = reply.send(()); }
                None => break,
            },
            _ = interval.tick() => cleanup(&pool, retention).await,
        }
    }
}

async fn write_batch(pool: &SqlitePool, records: &[TelemetryRecord]) {
    if records.is_empty() {
        return;
    }
    let mut transaction = match pool.begin().await {
        Ok(transaction) => transaction,
        Err(error) => {
            tracing::warn!(error = %error, "operational telemetry batch could not start");
            return;
        }
    };
    for record in records {
        let details = record.details.as_ref().map(Value::to_string);
        let retryable = record.retryable.map(|value| i64::from(u8::from(value)));
        if let Err(error) = sqlx::query(
            "INSERT OR IGNORE INTO telemetry_events(event_id,occurred_at_ms,kind,severity,component,operation,tool_name,category,error_code,outcome,duration_ms,task_id,turn_id,request_id,agent_id,execution_route,retryable,origin,message,details_json,provenance,schema_version) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,'server',?,?,'measured',1)",
        )
        .bind(&record.event_id)
        .bind(record.occurred_at_ms)
        .bind(record.kind)
        .bind(record.severity)
        .bind(record.component)
        .bind(&record.operation)
        .bind(record.tool_name.as_deref())
        .bind(record.category)
        .bind(record.error_code.as_deref())
        .bind(record.outcome)
        .bind(record.duration_ms)
        .bind(record.task_id.as_deref())
        .bind(record.turn_id.as_deref())
        .bind(record.request_id.as_deref())
        .bind(record.agent_id.as_deref())
        .bind(record.execution_route.as_deref())
        .bind(retryable)
        .bind(record.message.as_deref())
        .bind(details.as_deref())
        .execute(&mut *transaction)
        .await
        {
            tracing::warn!(error = %error, "operational telemetry record could not be persisted");
            return;
        }
    }
    if let Err(error) = transaction.commit().await {
        tracing::warn!(error = %error, "operational telemetry batch commit failed");
    }
}

async fn cleanup(pool: &SqlitePool, retention: TelemetryRetention) {
    let cutoff = now_ms().saturating_sub(retention.days.saturating_mul(24 * 60 * 60 * 1_000));
    loop {
        let deleted = sqlx::query(
            "DELETE FROM telemetry_events WHERE event_id IN (SELECT event_id FROM telemetry_events WHERE occurred_at_ms < ? ORDER BY occurred_at_ms LIMIT ?)",
        )
        .bind(cutoff)
        .bind(CLEANUP_BATCH)
        .execute(pool)
        .await;
        match deleted {
            Ok(result)
                if result.rows_affected() == u64::try_from(CLEANUP_BATCH).unwrap_or(u64::MAX) => {}
            Ok(_) => break,
            Err(error) => {
                tracing::warn!(error = %error, "operational telemetry retention cleanup failed");
                return;
            }
        }
    }
    let count: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM telemetry_events")
        .fetch_one(pool)
        .await
    {
        Ok(count) => count,
        Err(error) => {
            tracing::warn!(error = %error, "operational telemetry size check failed");
            return;
        }
    };
    let mut excess = count.saturating_sub(retention.max_events);
    while excess > 0 {
        let limit = excess.min(CLEANUP_BATCH);
        let result = sqlx::query(
            "DELETE FROM telemetry_events WHERE event_id IN (SELECT event_id FROM telemetry_events ORDER BY occurred_at_ms,event_id LIMIT ?)",
        )
        .bind(limit)
        .execute(pool)
        .await;
        match result {
            Ok(result) => {
                let deleted = i64::try_from(result.rows_affected()).unwrap_or(i64::MAX);
                excess = excess.saturating_sub(deleted);
                if deleted == 0 {
                    break;
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "operational telemetry size limit cleanup failed");
                break;
            }
        }
    }
}

pub(crate) fn stable_event_id(prefix: &str, material: &str) -> String {
    format!(
        "{prefix}-{}",
        Uuid::new_v5(&Uuid::NAMESPACE_OID, material.as_bytes())
    )
}

pub(crate) fn now_ms() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_millis())
            .unwrap_or(0),
    )
    .unwrap_or(i64::MAX)
}

pub(crate) fn sanitize_message(value: &str) -> Option<String> {
    let bounded: String = value
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .take(MAX_MESSAGE_BYTES)
        .collect();
    let redacted = redact_secrets(&bounded);
    let trimmed = redacted.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn redact_secrets(value: &str) -> String {
    const SENSITIVE: [&str; 8] = [
        "authorization",
        "bearer",
        "cookie",
        "password",
        "secret",
        "token",
        "api_key",
        "apikey",
    ];
    let mut output: Vec<String> = Vec::new();
    let mut redact_next = false;
    for word in value.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if redact_next {
            output.push("[redacted]".to_owned());
            // "Authorization: Bearer <token>" needs the token after the scheme.
            redact_next = lower.trim_matches(|ch: char| !ch.is_alphanumeric()) == "bearer";
            continue;
        }
        let sensitive = SENSITIVE.iter().find(|key| lower.contains(**key));
        let Some(key) = sensitive else {
            output.push(word.to_owned());
            continue;
        };
        if let Some(index) = word.find(['=', ':']).filter(|index| *index > 0) {
            let (key_part, value_part) = word.split_at(index + 1);
            if value_part.is_empty() {
                output.push(key_part.to_owned());
                redact_next = true;
            } else {
                output.push(format!("{key_part}[redacted]"));
            }
        } else if lower.trim_matches(|ch: char| !ch.is_alphanumeric()) == *key
            || lower.starts_with(key)
        {
            output.push(word.to_owned());
            redact_next = true;
        } else {
            output.push("[redacted]".to_owned());
        }
    }
    output.join(" ")
}

pub(crate) fn sanitize_details(value: &Value) -> Option<Value> {
    let mut object = serde_json::Map::new();
    if let Some(source) = value.as_object() {
        for (key, value) in source {
            let lower = key.to_ascii_lowercase();
            if [
                "token",
                "secret",
                "password",
                "authorization",
                "cookie",
                "content",
                "prompt",
            ]
            .iter()
            .any(|forbidden| lower.contains(forbidden))
            {
                continue;
            }
            match value {
                Value::String(text) => {
                    if let Some(text) = sanitize_message(text) {
                        object.insert(key.clone(), Value::String(text));
                    }
                }
                Value::Number(_) | Value::Bool(_) | Value::Null => {
                    object.insert(key.clone(), value.clone());
                }
                _ => {}
            }
        }
    }
    if object.is_empty() {
        return None;
    }
    let bounded = Value::Object(object);
    let encoded = bounded.to_string();
    (encoded.len() <= MAX_DETAILS_BYTES).then_some(bounded)
}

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
    if let Some(severity) = query.severity {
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

    let tool_rows = sqlx::query(
        "SELECT tool_name tool,COUNT(*) calls,COALESCE(SUM(CASE WHEN outcome='success' THEN 1 ELSE 0 END),0) success,COALESCE(SUM(CASE WHEN outcome='failure' THEN 1 ELSE 0 END),0) failure,COALESCE(SUM(CASE WHEN outcome='timeout' THEN 1 ELSE 0 END),0) timeout,COALESCE(SUM(CASE WHEN outcome='cancelled' THEN 1 ELSE 0 END),0) cancelled,COALESCE(CAST(AVG(duration_ms) AS INTEGER),0) average_duration_ms,COALESCE(MAX(duration_ms),0) max_duration_ms FROM telemetry_events WHERE kind='tool_call' AND occurred_at_ms>=? AND occurred_at_ms<? GROUP BY tool_name ORDER BY calls DESC,tool_name",
    )
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(pool)
    .await?;
    let mut tools = Vec::with_capacity(tool_rows.len());
    for row in tool_rows {
        let tool: Option<String> = row.try_get("tool")?;
        let tool = tool.unwrap_or_else(|| "unknown".to_owned());
        let samples: i64 = row.try_get("calls")?;
        let (p50, p95) = if samples >= MINIMUM_PERCENTILE_SAMPLES {
            percentiles(pool, &tool, from_ms, to_ms).await?
        } else {
            (None, None)
        };
        tools.push(ToolSummary {
            tool,
            calls: samples,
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

async fn percentiles(
    pool: &SqlitePool,
    tool: &str,
    from_ms: i64,
    to_ms: i64,
) -> Result<(Option<i64>, Option<i64>), sqlx::Error> {
    let row = sqlx::query(
        "WITH ranked AS (SELECT duration_ms,ROW_NUMBER() OVER (ORDER BY duration_ms) rn,COUNT(*) OVER () total FROM telemetry_events WHERE kind='tool_call' AND tool_name=? AND duration_ms IS NOT NULL AND occurred_at_ms>=? AND occurred_at_ms<?) SELECT MAX(CASE WHEN rn=(total*50+99)/100 THEN duration_ms END) p50,MAX(CASE WHEN rn=(total*95+99)/100 THEN duration_ms END) p95,MAX(total) total FROM ranked",
    )
    .bind(tool)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_one(pool)
    .await?;
    let total: Option<i64> = row.try_get("total")?;
    if total.unwrap_or(0) < MINIMUM_PERCENTILE_SAMPLES {
        return Ok((None, None));
    }
    Ok((row.try_get("p50")?, row.try_get("p95")?))
}

pub(crate) fn distinct_filter_values(
    events: &[StoredTelemetryEvent],
) -> (BTreeSet<String>, BTreeSet<String>) {
    let components = events.iter().map(|event| event.component.clone()).collect();
    let categories = events
        .iter()
        .filter_map(|event| event.category.clone())
        .collect();
    (components, categories)
}
