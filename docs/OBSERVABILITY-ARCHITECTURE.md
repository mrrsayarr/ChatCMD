# Observability architecture

Status: Phase 2.1. Persistent telemetry and a Diagnostics Center are implemented.
Token Analytics and the full Agent Monitor remain out of scope.

## Pipeline

```mermaid
flowchart LR
    A[MCP tool call] --> B[RuntimeHost::call_persisted]
    B --> C[ToolTelemetryRegistry<br/>in-memory snapshot]
    B --> D[OperationalTelemetryStore<br/>sanitize + bounded queue]
    D --> E[Batched SQLite writer]
    E --> F[(telemetry_events)]
    F --> G[GET /api/local/telemetry/summary]
    F --> H[GET /api/local/telemetry/events]
    C --> I[GET /api/local/diagnostics/tools]
    G --> J[Diagnostics Center]
    H --> J
    I --> K[Settings - Data - MCP performance]
```

There is one instrumentation boundary (`call_persisted`) and one telemetry
facade per concern. No parallel logging system was introduced.

## Module responsibilities

| Module | Responsibility |
| --- | --- |
| `crates/chatcmd-runtime/src/telemetry.rs` | Existing bounded in-memory metrics, redaction, active operations |
| `src/operational_telemetry.rs` | Durable record model, queue, writer, retention, sanitization, queries |
| `src/runtime_host/telemetry_persistence.rs` | Maps runtime results and diagnostics into records |
| `src/runtime_host/persistence.rs` | Measures the persisted call boundary |
| `src/runtime_host/finalization_watchdog.rs` | Emits `WATCHDOG_INTERRUPTION` diagnostics |
| `src/runtime_host/user_message.rs` | Emits `USER_MESSAGE_SYNC` diagnostics |
| `src/runtime_host/subagents/watchdog.rs` | Emits `SUBAGENT_STARTUP` / `BROWSER_EXTENSION` diagnostics |
| `src/api/telemetry.rs` | Authenticated local query API |
| `web/src/pages/DiagnosticsPage.tsx` | Error Center and historical MCP performance |
| `web/src/settings/DataSettings.tsx` | Process-lifetime MCP performance tab |

## Write path and failure isolation

- `call_persisted` computes a monotonic duration with `Instant`.
- A sanitized record is `try_send`-ed to a bounded queue (512).
- The writer batches up to 256 rows into one SQLite transaction.
- Queue overflow increments a dropped counter and is exposed by the events API.
- A telemetry persistence failure logs a local warning and never changes the
  MCP tool result. Security/audit records that already exist (approvals,
  timeline events) are not made best-effort by this change.

## Retention

The writer runs cleanup at start and hourly: 30 days by default, 200,000 rows
maximum, batched deletes. Task/timeline/user tables are never touched.

## Security boundaries

- The API is mounted under the existing authenticated `/api/local` router.
- No raw arguments, prompts, file contents, tokens, headers, cookies or
  environment values are stored.
- Message redaction happens before persistence and again before API output.
- Details keys containing token/secret/password/authorization/cookie/content/
  prompt are dropped.
- No remote exporter or external analytics provider exists.

## Tradeoffs

- **Single table** instead of separate tool and diagnostic tables: simpler
  retention and queries; the `kind` column separates semantics.
- **No task foreign key**: diagnostics survive task deletion; correlation is by
  ID, and the API does not join private task data.
- **Bounded queue, best effort**: protects MCP latency and correctness at the
  cost of possible drops under extreme load, which are counted rather than
  hidden.
- **No persisted aggregates yet**: daily summaries are computed from detailed
  rows. Retention of 30 days bounds the cost. If detail expires, aggregates
  expire with it; no aggregate table is claimed to exist.
- **Exact percentiles only with 20+ samples**: avoids presenting histogram
  interpolation as p95.

## Deferred

- Token analytics (no authoritative usage source).
- Persisted Error Center categories beyond the current tool/diagnostic records.
- Full Agent Monitor aggregation and parent/child timeline UI.
- 180-day aggregate retention (requires an aggregate table).
- Browser viewport automation in this environment.
