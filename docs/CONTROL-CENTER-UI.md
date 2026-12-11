# Control Center UI

Status: Phase 2.1. Two real observability surfaces exist in the existing React
application. No second frontend or framework was introduced.

## Information architecture

```text
Dashboard
Tasks
Sessions
Agents
Diagnostics          (NEW page: /diagnostics)
Skills
Settings
  Data
    Data                 SQLite diagnostics, retention, delete
    MCP performance      process-lifetime tool telemetry
    Diagnostic logs
    Extension logs
```

The function rail now has six primary links plus the stop action. The mobile
grid was updated from six to seven columns so the new link does not overflow.

## Diagnostics Center (`/diagnostics`)

Reads only persisted server data:

- UTC date range (`From`/`To` date inputs, inclusive end day).
- Summary cards: tool calls, error rate, average latency, slowest call,
  diagnostic count.
- Daily tool-call bars from `telemetry_events`.
- Tool breakdown: calls, success, failure, timeout, average, max, percentiles
  with sample count.
- Filters: severity, category, component, tool, task ID, message/operation
  search.
- Paginated event table (50 per page, server total).
- Details panel: time, operation, component, tool, error code, outcome,
  duration, retryability, task/turn/request, route, provenance, message,
  sanitized details JSON.
- Task link when `taskId` exists.
- Copy-summary and sanitized JSON export.
- Category-specific troubleshooting guidance.
- Loading, empty and failure states.

No chart is rendered from static or invented data. The bar chart is derived
from the returned daily counts.

## MCP Performance tab (Settings → Data)

Process-lifetime `ToolTelemetryRegistry` snapshot: calls, statuses, average and
max latency, retries, truncations, active operations and projection/lease
counters. It is explicitly labeled as in-memory since process start, not billing
data.

## Accessibility and responsiveness

- Tables use semantic `table` elements; clickable rows are keyboard focusable
  with Enter/Space activation and visible focus.
- Filters use native `label`/`input`/`select`.
- Detail and export actions are real buttons.
- CSS uses responsive grids; the mobile rail is updated to seven columns.
- Browser verification at 1440/768/390 px, horizontal overflow, console errors
  and full keyboard traversal were **not run** in this environment. They are
  UNVERIFIED, not PASS.

## Deferred

Observability overview, Token Analytics, a separate Agent Monitor page and
advanced charts are deferred. See `PHASE-2.1-ENGINEERING-REPORT.md`.
