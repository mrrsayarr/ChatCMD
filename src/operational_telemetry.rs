//! Bounded, local-only operational telemetry persistence.
//!
//! Records are sanitized before they enter the queue. The writer batches
//! inserts and never fails an MCP tool call: a full queue or a database error
//! only increments a dropped/error counter or emits a local warning.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const QUEUE_CAPACITY: usize = 512;
const BATCH_LIMIT: usize = 256;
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

mod queries;
pub(crate) use queries::*;
