# ChatCMD subagent lifecycle

Phase 2.2 · 2026-12-12 · See [validation](MCP-INTEGRATION-VALIDATION.md) and [finalization](FINALIZER-RELIABILITY.md).

```mermaid
flowchart LR
  P[Parent MCP client] --> M[chatcmd-mcp]
  M --> R[RuntimeHost registration]
  R --> S[(SQLite tasks and subagent_runs)]
  M --> H[Host sampling]
  M --> F[Extension fallback]
  F --> W[WebSocket and pending API]
  W --> U[GlobalSubagentFallbackBridge]
  U --> E[Chrome service worker]
  E --> T[ChatGPT child tab]
  T -->|agent_user_message with marker| M
  E -->|heartbeat and result| A[Local fallback API]
  A --> S
  M -->|claim, tool events and finalizer| S
  S -->|scoped report via agent_subagent_wait| P
```

## Ownership and admission

The parent must have a synchronized turn. The host derives the run ID from parent task, turn, name, request and serialized grant. A model hint is metadata. A process-local registration gate checks cancellation, configured capacity, retries and parent state. Zero disables creation. The SQLite writer is acquired before the transaction's duplicate lookup. The child task inherits the parent's agent, device, project and execution decision. Inserting the task and run is one transaction. A failed second insert rolls back both. This does not establish a distributed admission lock across independent server processes.

```mermaid
stateDiagram-v2
  [*] --> pending: reserve task and run
  pending --> pending: requested / started / retry
  pending --> running: worker claim
  pending --> failed: no claim or attempts exhausted
  pending --> stopped: cancel
  running --> running: progress or heartbeat
  running --> completed: accepted final report
  running --> failed: worker failure
  running --> stopped: cancel
  running --> timedOut: lease / hard deadline / previous boot
  completed --> [*]
  stopped --> [*]
  failed --> [*]
  timedOut --> [*]
```

Creation and reservation share a commit. Dispatch is route metadata. Waiting is a parent operation. Neither has a separate run status. An interrupted task may correspond to a timedOut run. A parent wait timeout is a snapshot and leaves the child active. Read each child's report, availability and work outcome before deciding whether the parent can finish.

## Browser routing

The browser prompt includes one CMDGPT_SUBAGENT_ID marker, explicit reserved task ID and turn ID. Claim checks the owning agent, reserved child and current run. Only the runtime assigns the boot worker and increments its attempt. Browser fallback attempts are a separate counter. A pending child with workerStarted=false and an absent or null worker ID is honest queue state.

The web bridge consumes realtime requests. On reconnect it also queries pending entries. A requested attempt with no heartbeat carries unclaimedDispatch=true. Focus and a 15-second online check revisit those entries when the extension answers a readiness ping. A started entry without a URL is never inferred to be fresh. Existing conversation URLs retain the reconnect path. The bridge coalesces in-flight sends. The extension checks session bindings and server heartbeat before and after loading a tab, and uses subagent ID plus attempt for request identity. These are per-profile protections. Cross-profile exactly-once submission is unproven.

The unclaimed watchdog has separate native and browser inactivity limits (60 and 180 seconds). Browser heartbeats are bounded by the runtime deadline. A prior boot owner is reconciled by the watchdog. Completed reports survive reopen. No extension can acquire a worker merely by reporting a heartbeat.

Source map: `src/runtime_host/subagents/{registration,lifecycle,watchdog}.rs`, `src/runtime_host/subagent_fallback.rs`, `crates/chatcmd-mcp/src/subagent_worker.rs`, `src/api/subagent_fallback*.rs`, `web/src/tasks/GlobalSubagentFallbackBridge.tsx`, `chatgpt-extension/background.js` and `crates/chatcmd-storage/src/subagent_report.rs`.
