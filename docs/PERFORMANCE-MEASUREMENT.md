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
