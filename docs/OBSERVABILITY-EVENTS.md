# Execution evidence

```mermaid
flowchart TD
  P[Parent task and turn] --> R[Run reservation]
  R --> D{Dispatch record}
  D --> S[Sampling route]
  D --> B[Extension fallback queue]
  B -. accepted callback .-> T[Tab evidence]
  B -. early response .-> A[Awaiting MCP sync]
  R --> W[Worker claim]
  W --> M[Successful agent_user_message]
  M --> C[Child tool activity]
  C --> F[Recorded finalizer]
  C --> X[Failure or timeout]
  F --> E[Completed child]
  E -. separate observation .-> H[Parent wait returned]
```

This diagram describes possible observations. A run can omit stages. The server orders persisted timestamps in milliseconds with a stable tie breaker. Equal timestamps do not prove causal order. Earlier records may have no browser metadata.

| Source | Evidence | Interpretation |
| --- | --- | --- |
| tasks, subagent_runs | parent_created, child_reserved, worker_claimed, child_* | Task creation, run creation, recorded worker start and terminal timestamps. Pending alone proves only reservation. |
| timeline_events | dispatch_recorded, browser_queued, awaiting_mcp_sync, finalization_pending | Dispatch route and explicit status changes. The mode filter uses the recorded route or fallback attempts. |
| Accepted fallback callback | browser_tab_assigned | Optional numeric tab ID supplied by the bridge. A tab can later close or be reused. |
| Child timeline | tool_started, approval_pending, mcp_synced | Tool start, approval wait or successful user-message synchronization. |
| telemetry_events | tool outcomes, diagnostic | Correlate a start and outcome by request ID. Count calls from tool telemetry only. |
| Assistant status | finalizer_received, browser_final | An explicit agent_turn_complete record and a recovered browser result have distinct labels. |
| Parent tool telemetry | parent_wait_returned | Successful wait in the same parent turn after child completion. A wait may cover siblings. It cannot prove subsequent model activity. |

## Following a run

Search by parent task, child task, worker, execution mode, category and UTC interval. The run ID connects its parent task and parent turn with the child task. Child task and time scope join telemetry and timeline records. Worker attempt and browser fallback count have different meanings. Include the run creation date in searches. The stage window may omit an older parent creation or a later completion.

A failed reservation may leave no run after rollback. Search Errors by time and request. Registration reports SQLite extended code 517 as SQLITE_BUSY_SNAPSHOT when detected and uses reservation_failed otherwise. An incident can precede recovery. Missing events can also reflect queue drops, retention, an older client or a truncated page. The timeline projects selected scalar fields and does not return conversation bodies.
