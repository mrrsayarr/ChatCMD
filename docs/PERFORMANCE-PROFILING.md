# MCP performance profiling

## What is timed

The existing monotonic Instant in `src/runtime_host/persistence.rs` measures elapsed time inside the persisted tool call boundary. It does not time the model's surrounding reasoning turn. Authorization, storage, approval and waits inside a call can contribute. There is no independent queue timer. An intentional wait can dominate a ranking. Compare like tools with similar arguments and outcomes.

```mermaid
sequenceDiagram
  participant H as HTTP client
  participant R as Runtime
  participant W as Telemetry writer
  participant S as SQLite
  H->>R: MCP call
  Note over R: Start monotonic timer
  R->>R: Policy, execution and in-call waits
  R-->>W: Submit bounded record with elapsed ms
  R-->>H: Result
  W->>S: Batch persistence
```

## Reading the numbers

In `src/operational_telemetry/queries.rs`, tool_call records in the selected UTC interval count once per stored invocation. Failure rate is (failure + timeout) / calls. Cancellation remains separate. The dashboard leaves an empty rate undefined. The leading category is the most frequent recorded category among failures and timeouts, with alphabetical tie breaking.

SQLite ranks measured durations per tool in one query. Null durations add to call counts but have no percentile rank. Median averages the two central observations for even samples. The legacy p50 and p95 use nearest rank and require 20 measurements. A missing p95 means insufficient evidence. The fixture suite includes an empty database and a 10,000-row case. The query still has to rank matching records. Narrow the date range on busy machines.

## Isolated measurement on Windows, 2026-12-12

Run from the repository after the build steps in the [engineering report](PHASE-2.3-ENGINEERING-REPORT.md).

```powershell
node scripts/phase22-live.cjs target/phase22-build/debug/chat-cmd-client.exe --diagnostics --bench
```

The harness warms up with five calls and runs eight ten-call blocks in ABBA BAAB order. Each call is an authenticated agent_subagent_wait with timeoutMs 250 and allFinished true. B starts concurrent summary, event page, health and timeline reads every fifth call. Both groups use the same server, session and isolated database with recording enabled. Durations below are client wall-clock milliseconds.

| Load | n | Mean | Median | p95 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| A, no additional reads | 40 | 83.609 | 82.797 | 91.439 | 100.212 |
| B, eight bursts of reads | 40 | 82.135 | 81.124 | 99.135 | 103.824 |

Median changed by −1.673 ms and p95 by +7.697 ms using unrounded samples. The server recorded 86 successful waits including warmup and the lifecycle call, with mean 6 ms, median 6 ms, p95 8 ms and maximum 22 ms. HTTP and client work are outside this server metric.

One short run cannot demonstrate a speedup or rule out a tail-latency regression. It measures concurrent read load only. Recording was never disabled. Repeat across independent databases, representative tools and larger histories before drawing production conclusions.
