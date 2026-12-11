# Phase 2.1 engineering report

## Environment

- Model: SubQ Savant 1.4 Free.
- Repository: `C:\Users\msy\Documents\ChatCMD`.
- Branch / HEAD: `main` / `e604ac8`.
- Dirty worktree on entry, including user work and earlier finalizer fixes. It
  was preserved; no reset, clean or stash.
- Checkpoint: `C:\Users\msy\AppData\Local\Temp\opencode\chatcmd-checkpoint-20261211-223846`
  (`tracked.patch`, `status.txt`, `worktree.tar.gz`).
- Toolchain: rustc/cargo 1.100.1, Node 26.13.1, npm 11.20.0, git 2.56.1.
- Running ChatCMD instance: not available. No original runtime logs or user
  database were inspected or modified.

## Baseline

| Suite | Baseline before Phase 2.1 | Final |
| --- | --- | --- |
| Rust main binary | 320 passed, 0 failed, 1 ignored | 333 passed, 0 failed, 1 ignored |
| Rust `chatcmd-runtime` | 148 passed, 1 failed (Windows symlink privilege), 2 ignored | unchanged |
| Rust `chatcmd-storage` | not baselined | all tests pass after fixing two hardcoded schema-version assertions |
| Web suite | 253 passed, 13 failed (`compactUi` baseline) | 259 passed, 13 failed (same baseline) |
| TypeScript | clean | clean |
| Web production build | success with chunk-size warning | success with the same warning |

The `compactUi` failures were reproduced with this phase's web changes removed.
The `chatcmd-runtime` symlink failure is Windows error 1314 (privilege), not a
source defect.

## Schema migration

`crates/chatcmd-storage/migrations/0027_operational_telemetry.sql` adds one
strict table, `telemetry_events`, with six indexes. `CURRENT_SCHEMA_VERSION` is
now 27. The migration is additive: it creates a new table and updates the
schema-version metadata. It does not alter or delete existing rows.

Two existing upgrade tests hardcoded `CURRENT_SCHEMA_VERSION == 26`; they now
compare against the exported constant. This is a test-maintenance fix, not a
production behavior change.

## Telemetry architecture

`MCP tool call -> call_persisted -> sanitized TelemetryRecord -> bounded queue
(512) -> batched writer (max 256/tx) -> telemetry_events -> query API -> UI`.

- Duration uses a monotonic `Instant`.
- The hot path never awaits SQLite; it uses `try_send`.
- Queue overflow drops records and increments a counter exposed by the API.
- A persistence error logs a local warning and never fails the MCP call.
- One writer task per process, started from `main`.
- Retention: 30 days / 200,000 rows by default, hourly batched cleanup,
  configurable with `CHATCMD_TELEMETRY_RETENTION_DAYS` and
  `CHATCMD_TELEMETRY_MAX_EVENTS`.

## Diagnostic categories

Tool failures are classified from the runtime error contract into
AUTHORIZATION, USER_MESSAGE_SYNC, WORKSPACE_RESOLUTION, FILESYSTEM, DATABASE,
AGENT_DISPATCH, PTY_RUNTIME or UNKNOWN. Explicit lifecycle diagnostics cover
WATCHDOG_INTERRUPTION, SUBAGENT_STARTUP, BROWSER_EXTENSION and Windows command
spawn failure. Classification is not a root-cause confirmation.

## Error Center

The `/diagnostics` page provides UTC range selection, summary cards, severity /
category / component / tool / task / search filters, pagination, a details
panel, task links, copy summary, sanitized JSON export, retryability, provenance
and troubleshooting guidance. It reads only persisted server rows.

## MCP performance history

Historical tool metrics come from `telemetry_events`: calls, success, failure,
timeout, cancellation, average and max duration, error rate, per-tool
breakdown, daily buckets, and exact p50/p95 only with at least 20 raw samples.
Histogram buckets are never shown as exact percentiles. A range without data
shows an empty state, not fabricated history.

## Security and redaction

- The API is under the existing authenticated `/api/local` router.
- Messages are bounded, control-character filtered and redacted for
  authorization/bearer/token/password/secret/cookie patterns before persistence
  and again before output.
- Details drop sensitive keys and accept only scalar whitelisted values.
- No raw arguments, prompts, file contents, tokens, headers, cookies or
  environment values are stored.
- No external telemetry provider or remote upload exists.
- Authorization, workspace scopes, approval grants and MCP authentication were
  not changed.

## Performance

Measured on this host in a debug test build: 400 records persisted through the
queue and batched writer in **45.4 ms** end to end (~0.11 ms/record). This is one
functional run including test DB overhead, not a cross-platform benchmark.
The MCP hot path remains a bounded non-blocking send. No improvement is claimed.

## Tests

- `cargo test --bin chat-cmd-client`: 333 passed, 0 failed, 1 ignored.
- `cargo test -p chatcmd-runtime`: 148 passed, 1 failed (Windows symlink
  privilege), 2 ignored.
- `cargo test -p chatcmd-storage`: all pass.
- Web targeted: 24 passed across `diagnosticsData`, `toolTelemetry` and
  `taskTimeline`.
- Full web suite: 259 passed, 13 pre-existing `compactUi` failures.
- `tsc -b`: pass. `npm run build`: pass.
- New coverage: queue/full drop, write+query, dedup, p95 gating, pagination,
  retention (age and row cap), schema rejection, restart persistence, redaction,
  API summary/events, invalid range.

## Browser verification

Not run. This environment has no browser automation or running UI instance.
1440/768/390 px layout, console errors and full keyboard traversal are
UNVERIFIED.

## Known limitations

- No live external OpenCode/browser session; MCP finalizer behavior is verified
  at LEVEL 3/4 in the test harness only.
- The watchdog still cannot distinguish long model reasoning from abandonment;
  it releases to `interrupted`, never success.
- Token analytics is blocked: no authoritative token usage source.
- Percentiles need 20+ samples; no persisted aggregate table exists.
- Daily aggregates expire with detailed rows (30-day default).
- `compactUi` web tests remain a known baseline failure.
- Windows symlink test requires a privilege this environment lacks.

## Recommended next phase

Add a persisted aggregate table for 180-day summaries, a client-side progress
lease for long reasoning, token usage ingestion when a provider reports it, and
browser-based responsive/accessibility verification.

## Overall verdict

**PARTIAL** for the full Control Center specification; the implemented vertical
slice (capture → SQLite → API → Diagnostics UI) is complete and verified by
automated tests. Live integration and browser verification remain UNVERIFIED.
