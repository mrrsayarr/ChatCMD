# Diagnostics Center

The local GUI at `/diagnostics` reads ChatCMD's existing operational store. Phase 2.3 adds two read endpoints and a browser probe. Task execution, approval, lease ownership and finalization remain with the runtime.

```mermaid
flowchart LR
  Host[Runtime and fallback callbacks] -->|try_send| Q[Bounded telemetry queue]
  Q --> Writer[Batch writer]
  Writer --> DB[(SQLite)]
  Host -->|task and run transactions| DB
  DB --> API[Local GUI telemetry queries]
  API --> UI[Diagnostics]
  Socket[Existing realtime notifications] -->|invalidate| UI
  UI -->|status request| Bridge[Optional extension]
  Bridge -->|connection and matching tab flags| UI
  UI -->|explicit action| File[Projected JSON download]
```

## Reading the screen

| Section | Data and freshness |
| --- | --- |
| Overview | Range totals and daily counts, live task and queue counts, optional bridge, recent events |
| MCP performance | Per-tool aggregates, sorting, slow and high-error tools, expandable rows |
| Subagent timeline | Runs created in the interval, expandable correlated stages |
| Errors | Non-info events, filters, evidence, possible explanations and retry guidance |
| Health checks | Read probes and recorded incident counts, including unknown states |

Under `/api/local/telemetry/`, GET `summary` and `events` serve aggregates and pages. GET `health` reads storage and configuration. GET `timeline` selects runs and fetches capped evidence for each run. Dates in the UI include the final UTC day. The API uses [fromMs, toMs), defaults to seven days and limits ranges to 366 days. Events default to 50 rows with a maximum of 200. The UI requests ten runs at a time. The API permits 25 and returns at most 250 stages per run with a truncation flag.

The existing socket invalidates visible data. A five-second timer combines matching events. Hidden documents defer updates. Activity refreshes health, the first visible event page and the visible timeline. Refresh recomputes totals. Stale totals block snapshot export. Reconnection triggers refresh. Effects abort obsolete requests and clean up listeners and timers. Separate reads may see different commits.

## Storage and safety

Migration 27 already supplies telemetry storage and indexes. No schema migration, new service or browser log import is needed. The existing 512-slot queue allows non-blocking submission. Batches hold up to 256 records. Drops can make counts incomplete. The drop counter is process-local. Startup and hourly cleanup work in bounded chunks of 500, so limits are soft between cleanup passes.

| Setting | Default | Accepted range |
| --- | ---: | ---: |
| CHATCMD_TELEMETRY_RETENTION_DAYS | 30 | 1–3650 |
| CHATCMD_TELEMETRY_MAX_EVENTS | 200000 | 1000–10000000 |

The local GUI gate protects telemetry reads and rejects cross-site and extension callers. The browser probe returns availability flags without tab titles, URLs or credentials. A matching tab cannot establish authorization. The extension's own capped log remains separate. No health probe invokes an MCP tool, grants permission or starts a task.

Tool errors use structured codes and categories. Downloads and clipboard text project selected fields in `web/src/pages/diagnosticsData.ts`. Free text, details, conversation bodies, arguments, headers and arbitrary ID strings are excluded. Recognized IDs may still link activity across exports. Review files before sharing. Snapshot export covers the current event page plus range statistics and health. Single-event export has narrower scope. No automatic upload occurs.

See [events](OBSERVABILITY-EVENTS.md), [profiling](PERFORMANCE-PROFILING.md) and [troubleshooting](TROUBLESHOOTING.md).
