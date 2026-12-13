# Performance measurement

## What is measured

`crates/chatcmd-runtime/src/telemetry.rs` measures the persisted MCP tool-call
boundary with a monotonic `Instant`:

- queue wait before dispatch,
- total duration,
- terminal status (`success`, `failure`, `cancelled`, `timeout`),
- fixed duration and queue-wait histograms (1/5/10/50/100/500/1000 ms/overflow),
- files/entries scanned, bytes read/written/output,
- progress events, retries, truncations, artifact externalizations.

Metrics are grouped by `(tool, class, status)`. Histogram buckets are coarse by
design; the UI therefore shows calls, average latency and slowest call. It does
not claim a p95 value.

## Why no p95 in the UI

A p95 from aggregated histogram buckets would be an interpolation, not a
measured percentile. The assignment requires stating the sample count and not
displaying p95 without sufficient samples. The current snapshot exposes
per-group call counts and a histogram, so a future percentile view must be
explicitly labeled as a histogram estimate or be computed from persisted raw
samples.

## Instrumentation overhead

ADR 0019 records the earlier Plan 19 Windows benchmark on its validation host:
10,000-call batches measured 1.32–1.39 ms with telemetry disabled and
5.81–5.97 ms enabled (about 0.45 microseconds incremental per call). These
numbers describe that host and are not a cross-platform guarantee.

No new benchmark was run in this phase. The new UI only reads an existing
snapshot endpoint; it adds no hot-path work.

## Known gaps

- The snapshot is process-lifetime only; there is no historical trend or
  retention.
- Cancelled and interrupted calls are counted by their terminal status; they are
  not merged into failures.
- There is no token or cost measurement because the MCP route does not report
  model usage.

## Phase 2.1 persistence measurement

Measured on the Windows development host in a debug test build:

- Workload: 400 sanitized tool-call records queued and flushed through the
  bounded writer into one SQLite database.
- Result: **45.4 ms** end to end (queue + sanitization + batched transaction),
  about **0.11 ms per record**.
- Sample source: `runtime_host::operational_telemetry_tests::batched_persistence_stays_within_a_generous_latency_budget`.

This is one functional-test run, not a Criterion benchmark, and it includes
test database overhead. It is not a cross-platform latency guarantee. The MCP
hot path does not await SQLite: it performs one bounded `try_send`. The
pre-existing tool-telemetry overhead measurement in ADR 0019 remains the
reference for the in-memory registry (about 0.45 microseconds incremental per
call on its validation host).

No claim of improvement is made: this phase adds best-effort persistence, and
the overhead is bounded by the queue design rather than eliminated.

## Phase 2.6.1 source-state measurement and optimization

Method: `command_source_state::tests::records_snapshot_cost_for_bounded_fixtures`
(marked ignored, run explicitly with `--ignored --nocapture`), release profile,
three samples per fixture, median reported, disposable temp directories. The
real workspace measurement is read-only and uses `CHATCMD_BENCH_ROOT`.

Release medians observed across two runs (host load varied):

| Fixture | Median per snapshot |
| --- | --- |
| 200 files × 1 KiB (0.2 MB) | 25–42 ms |
| 2,000 files × 8 KiB (16 MB) | 276–354 ms |
| 5,000 files × 16 KiB (80 MB) | 618–723 ms |
| Real ChatCMD workspace | 150–257 ms |

`command_run` captures this twice (before and after), so the real workspace cost
is roughly 300–500 ms per command before process time. `node --version` alone
measured 46–75 ms. The cost scales with file count (per-file metadata/open
latency, roughly 125–200 microseconds per file on this host), not primarily with
the 256 MiB byte cap.

Implemented optimization (minimum change):

- When the before snapshot is already incomplete, the after snapshot is skipped.
  Freshness evidence requires `complete=true` in both snapshots, so a second
  scan cannot change the verification outcome.
- When the process failed to spawn, the before snapshot is reused as the after
  snapshot because no process existed to change the source.

Measured effect on a forced-incomplete fixture (16 MB fixture, 8 MB budget):
one capture 204 ms, two captures 406 ms → the optimization saves about
**202 ms per command** (about 50% of source-state cost) for that scope.
Complete workspaces keep both snapshots and showed no regression.

Rejected alternatives: metadata-only caching would miss a same-size content
change with a restored mtime (covered by
`snapshot_detects_same_size_change_with_restored_mtime`), and parallel hashing
would either change the digest algorithm or require buffering large contents.
Debug-profile numbers are 2–3x slower and were not used for claims.
