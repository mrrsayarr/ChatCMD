# ADR 0027: Observability and Control Center scope for Phase 2

## Status

Accepted for the implemented subset; remaining work is explicitly deferred.

## Context

The repository already has a bounded local tool-telemetry registry (ADR 0019),
an authenticated diagnostics endpoint, SQLite timeline/task/subagent tables, and
a React web application. The assignment requested token analytics, an error
center, MCP performance, an agent monitor and persisted telemetry history.

## Decisions

### Telemetry persistence strategy

Keep the existing in-memory `ToolTelemetryRegistry` as the single facade and do
not add a SQLite telemetry table in this phase. Reasons: no authoritative token
usage exists to model, per-call synchronous writes would add hot-path cost, and a
new table without a retention/aggregation design would be an unfinished
migration. A future persisted store must consume the same facade and preserve
ADR 0019's redaction rules.

Alternative rejected: writing every call to SQLite immediately. It adds latency
and unbounded growth without a proven query need.

### Usage provenance model

Only provider/host-reported usage may be REPORTED. The MCP route currently
reports resource and latency counters, not model tokens. Therefore token usage is
UNAVAILABLE and no Token Analytics page was built. No estimation was invented.

Alternative rejected: estimating tokens from text length and showing them as a
total. That would violate the accuracy requirement.

### Browser fallback repair approach

Preserve the existing guarded handshake and browser-final recovery. Do not treat
tab opening, prompt insertion or a browser answer as worker startup. Do not
fabricate worker IDs or completion callbacks.

### Event deduplication

Tool events use the MCP request/activity ID. Finalizer and quality events use
`taskId + turnId`, so duplicate request IDs cannot create a second authoritative
completion. Browser-final events are a distinct provider/source and are not
collapsed into MCP finalizers.

### Retention

No new telemetry retention job. Existing application data-retention settings and
bounded in-memory limits remain authoritative.

### Aggregation strategy

Aggregate in the telemetry registry; expose a bounded snapshot; render it
directly. No client-side aggregation that could drift from server truth.

### UI routing

Place the new view under Settings -> Data as "MCP performance" instead of adding
a seventh top-level rail item. This preserves the existing responsive navigation.

### Security and authorization boundaries

Telemetry remains local-only and redacted at the registry. The diagnostics
endpoint stays behind the existing local API authentication. No execution
permission, workspace scope or MCP token handling changed.

## Consequences

- Real, trustworthy MCP performance data is visible now.
- Historical trends, token analytics, structured error persistence and the full
  Agent Monitor remain deferred.
- No migration or data-loss risk was introduced.
