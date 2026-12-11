# Agent lifecycle

This document describes the lifecycle implemented in `src/runtime_host` and
`src/api`. It complements `docs/MCP-ERROR-DIAGNOSTICS.md`.

## Task states

`TaskStatus` (`crates/chatcmd-core/src/models.rs`) is:

`pending`, `running`, `completed`, `failed`, `stopped`, `interrupted`.

`interrupted` is an unconfirmed terminal release, not success. A later MCP call
reopens the task to `running` unless it was explicitly stopped.

```mermaid
stateDiagram-v2
    [*] --> pending: task created, approval required
    pending --> running: approved / MCP call
    running --> completed: agent_turn_complete persisted
    running --> stopped: user stop
    running --> failed: task failure
    running --> interrupted: watchdog inactivity release
    interrupted --> running: later MCP activity
    interrupted --> completed: late agent_turn_complete
    completed --> running: later MCP activity
    stopped --> running: new user message only
```

## Turn finalization

- `agent_turn_complete` requires a non-empty final content and no active tool in
  the same task/turn.
- The finalizer event and quality metadata are keyed by task+turn, so retries and
  duplicate request IDs cannot create a second authoritative completion.
- The watchdog writes `status=interrupted` with `autoFinalized=true`,
  `finalizerMissing=true`, `reason=finalizer_timeout`. It never counts as a
  finalizer.
- The web UI ignores auto-finalized events when finding a completion and shows
  the missing-finalizer warning until a real response arrives.

## Subagent states

`subagent_runs.status`:

`pending`, `running`, `completed`, `failed`, `stopped`, `timedOut`,
`interrupted`.

Lease fields: `worker_id`, `attempt`, `lease_expires_at_ms`,
`last_heartbeat_at_ms`, `max_runtime_ms`, `started_at_ms`.

The subagent watchdog expires runs with an expired lease, an exceeded hard
deadline, or a worker restart, then cleans up the child task/terminals/grants and
publishes `timedOut`. A renewed lease wins against a watchdog using an older
snapshot because the transition rechecks the deadline in the write.

## Browser fallback stages

The persisted `fallback_state` is `none`, `requested`, `started`, `claimed`,
`exhausted`.

```mermaid
sequenceDiagram
    participant P as Parent agent
    participant M as ChatCMD MCP
    participant E as Browser extension
    participant C as Child agent
    P->>M: agent_subagent_start
    M->>M: register child (pending)
    alt MCP sampling available
        M->>C: sampling dispatch (workerStarted=true)
    else no sampling
        M->>E: request browser fallback (requested)
        M-->>P: dispatchMode=extensionFallback, workerStarted=false
        E->>M: started / tab identity
        C->>M: agent_user_message (marker) -> claimed
        C->>M: tools + progress
        C->>M: agent_turn_complete
    end
    M-->>P: agent_subagent_wait final report
```

`workerStarted=true` is only returned when the MCP sampling worker actually
started and synchronized the child. A browser tab, inserted prompt or browser
answer does not set it. If a browser answer arrives before MCP synchronization,
it is rejected and retried or exhausted; it is not accepted as child success.

## Recovery rules

- A child can be recovered from a fenced, settled browser answer only when the
  run is claimed/running, identities match, one delegated turn exists, and no
  tool or descendant is active. The stored event is
  `provider=chatgpt_web`, `finalizerMissing=true`,
  `recoveredFromBrowser=true`, `completionSource=browserFinal`.
- Browser recovery never impersonates `agent_turn_complete` and never verifies
  the work. The parent must review the report.
- Unclaimed fallback runs expire after the configured attempt window; the parent
  sees a terminal failure instead of waiting forever.
