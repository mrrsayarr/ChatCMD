# Telemetry data model

Status: Phase 2.1 implementation. One additive SQLite table was added in
migration `0027_operational_telemetry.sql`.

## Durable table: `telemetry_events`

```mermaid
erDiagram
    telemetry_events {
        TEXT event_id PK
        INTEGER occurred_at_ms
        TEXT kind "tool_call | diagnostic"
        TEXT severity "info | warning | error | critical"
        TEXT component
        TEXT operation
        TEXT tool_name
        TEXT category
        TEXT error_code
        TEXT outcome
        INTEGER duration_ms
        TEXT task_id
        TEXT turn_id
        TEXT request_id
        TEXT agent_id
        TEXT execution_route
        INTEGER retryable
        TEXT origin
        TEXT message
        TEXT details_json
        TEXT provenance
        INTEGER schema_version
    }
```

There is deliberately no foreign key to `tasks`: diagnostics are operational
history and must survive task deletion. `task_id`/`turn_id` are correlation only.

### Field rules

| Field | Rule |
| --- | --- |
| `event_id` | Stable UUIDv5-derived identity; primary key and dedup boundary |
| `occurred_at_ms` | UTC epoch milliseconds |
| `kind` | `tool_call` for measured MCP calls, `diagnostic` for lifecycle events |
| `severity` | Finite allowlist |
| `component` | Bounded origin, for example `mcp` or `runtime` |
| `operation` | Tool or operation name, bounded |
| `tool_name` | MCP tool name when applicable |
| `category` | Diagnostic classification when applicable |
| `error_code` | Runtime error code, never a raw stack trace |
| `outcome` | `success`, `failure`, `timeout`, `cancelled`, `interrupted`, `rejected`, `failed` |
| `duration_ms` | Measured monotonic duration where available |
| `task_id`/`turn_id`/`request_id`/`agent_id` | Correlation only |
| `execution_route` | `mcp`, `extensionFallback`, etc. when known |
| `retryable` | NULL when unknown, 0/1 otherwise |
| `origin` | `server` today |
| `message` | Sanitized, truncated, secret-redacted |
| `details_json` | Small whitelisted object; sensitive keys dropped |
| `provenance` | `measured` for durations/counts |

Never stored: raw tool arguments, user prompts, file contents, bearer tokens,
authorization headers, cookies, environment variables, MCP endpoint secrets or
raw stack traces.

## Indexes

Chosen for the actual query patterns:

- `occurred_at_ms` for range scans and retention.
- `(kind, occurred_at_ms)` for tool metrics.
- `(severity, occurred_at_ms)` for the Error Center.
- `(category, occurred_at_ms)` for category filters.
- `(tool_name, occurred_at_ms)` for per-tool aggregates/percentiles.
- `(task_id, occurred_at_ms)` for task drill-down.

## Identity and deduplication

- Tool call: `UUIDv5(agent_id + request_id + tool)`.
- Diagnostic: `UUIDv5(component + event_key)`, where `event_key` is a stable
  lifecycle identity such as `watchdog:<task>:<turn>:<lastActivity>`.
- Insert uses `INSERT OR IGNORE`. A retry or replayed batch cannot double count.
- Finalizer/quality timeline events are separate and use task+turn identity.

## Aggregation semantics

- Calls = rows with `kind='tool_call'`.
- Success/failure/timeout/cancelled = `outcome` buckets.
- Error rate = `(failure + timeout) / calls`, 0 when no calls.
- Average/max latency use only `duration_ms` values.
- p50/p95 are exact nearest-rank values over raw samples, returned only when a
  tool has at least 20 samples. Histogram buckets are never presented as exact
  percentiles.
- Daily buckets use SQLite `date(occurred_at_ms/1000,'unixepoch')`, i.e. UTC days.
  The UI sends UTC day boundaries, so there is no local-time ambiguity.
- A range with no rows yields zero calls and unavailable percentiles, never
  invented history.

## Retention and bounds

- Default detailed retention: 30 days.
- `CHATCMD_TELEMETRY_RETENTION_DAYS` overrides it (1..3650).
- Default hard cap: 200,000 rows.
- `CHATCMD_TELEMETRY_MAX_EVENTS` overrides it (1,000..10,000,000).
- Cleanup runs when the writer starts and hourly afterwards, in indexed batches
  of 500 rows. It never touches task, timeline or user tables.
- The existing user data-retention setting is not repurposed for operational
  diagnostics, to avoid deleting evidence on a short conversation-retention
  window.

## Ingestion queue

- Bounded channel capacity: 512 records.
- Writer batches up to 256 records per transaction.
- When the queue is full the record is dropped and a counter increments; the MCP
  tool call is never blocked or failed.
- A database error logs one local warning and drops that batch. No recursive
  telemetry write is attempted.

## In-memory registry

`ToolTelemetryRegistry` (ADR 0019) remains the process-lifetime view used by
`GET /api/local/diagnostics/tools`. The durable table is separate and is queried
by `GET /api/local/telemetry/summary` and `GET /api/local/telemetry/events`.
