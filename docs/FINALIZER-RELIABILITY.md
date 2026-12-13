# Finalizer reliability

## Browser callback ordering

```mermaid
sequenceDiagram
  participant E as Extension observer
  participant A as Local fallback API
  participant C as Child MCP client
  participant D as SQLite
  participant P as Parent
  E->>A: settled answer with evidence, attempt N
  A->>D: record first observation for run and attempt
  A-->>E: awaiting_mcp_sync, no retry
  alt MCP arrives before retry
    C->>D: claim and synchronize delegated turn
    alt normal finalizer
      C->>D: agent_turn_complete
    else missing callback
      E->>A: repeat correlated evidence
      A->>D: persist candidate digest
      E->>A: repeat after quiet window
      A->>D: revalidate, commit browser report and terminal status
    end
    P->>D: agent_subagent_wait
    D-->>P: report with provider and verification
  else still pending after synchronization window
    E->>A: repeat observation
    A->>D: advance only matching pending attempt, or fail at three
  end
```

The content monitor waits for stable non-generating text and keeps probing while unacknowledged. For an evidence-bearing, nonempty completion arriving before claim, the server records only a timestamp and attempt under a deterministic timeline key. Repetitions cannot reset its 12-second window. This window is evaluated on callbacks. Without another callback the watchdog still bounds the run. Legacy replies without evidence retain the existing retry path. The pre-claim observation cannot produce a report.

After claim, a separate 12-second server grace binds the digest to conversation, answer, DOM message IDs, delegated turn, worker attempt and latest activity. It also requires at least 12 seconds of browser stability. A current lease, hard deadline, active tasks, bound conversation and one unambiguous MCP user turn are required. Active tools or descendants invalidate the candidate. Recovery commits the report, run and task completion and grant revocation together, then publishes the parent event. The source is browserFinal with unknown verification and finalizerMissing=true. A browser answer does not prove successful work.

The started, retry and exhaustion callbacks now persist identity with their state change in a single writer transaction. A rejected identity or failed child status write rolls back the change. Stale attempts cannot advance the counter. Exhaustion produces failure.

## Inactivity and disconnect

The runtime checks for live tools, pending/running children and recent timeline activity before interrupting an idle running turn. The default finalization grace is 120 seconds (configurable 30–3600). A late valid finalizer can complete an interrupted turn. Repeating an MCP finalizer retains the authoritative answer. A stopped task remains stopped. Silence alone cannot distinguish a lost callback from disconnected or quiet reasoning. No new unconditional keepalive is emitted.

Evidence: `src/api/subagent_browser_completion{,_tests,_guard_tests}.rs`, `src/api/subagent_fallback_tests.rs`, `src/runtime_host/{finalization_watchdog,mcp_finalizer_session_tests,agent_lifecycle}.rs`, `chatgpt-extension/content-chatgpt-monitor.js`. Fault injection covered expired leases and child update rollback. Browser DOM evidence was simulated. Real signed-in tab loss and reconnection remain unverified.
