# MCP error diagnostics

This document collects diagnosis notes for MCP-side failures that are visible in the
ChatCMD UI. It separates what the code can prove from what still depends on the external
agent or browser client.

## Agent Finalizer and Turn Lifecycle

### Verified completion protocol

A turn is finalized only by an `agent_turn_complete` MCP call that reaches the runtime
host and is persisted:

- `src/runtime_host/agent_lifecycle.rs` rejects the call while a tool in the same
  `taskId` + `turnId` is still active (`active_tools_running`).
- The call is rejected with `final_response_required` when the final content is empty.
- `src/runtime_host/persistence.rs::save_agent_event` then persists the task as
  `completed` and appends one `assistant/status` timeline event containing the final
  content.

The MCP result envelope advertises the contract: non-finalizer results carry
`finalizer: "agent_turn_complete"` and `requiresFinalization: true`; the finalizer result
carries `completed: true` and `requiresFinalization: false`
(`src/runtime_host/persistence.rs::enrich_tool_result`).

The browser route is different. A browser child may be recovered from a fenced,
settled browser answer by `src/api/subagent_browser_completion.rs`. That path stores
`completionSource=browserFinal`, `mcpFinalizerReceived=false`, `finalizerMissing=true` and
`recoveredFromBrowser=true`. It is lifecycle completion, not verified work.

### Lifecycle state diagram

```mermaid
stateDiagram-v2
    [*] --> running: first MCP call / user message
    running --> running: tool call, progress, subagent work
    running --> completed: agent_turn_complete (content persisted)
    running --> stopped: user stop
    running --> failed: subagent/task failure
    running --> interrupted: finalization watchdog (no activity in grace)
    interrupted --> running: later MCP activity reopens the task
    interrupted --> completed: late agent_turn_complete
    completed --> running: later MCP activity reopens the task
    stopped --> running: new user message only
```

`interrupted` is an existing task state in `crates/chatcmd-core/src/models.rs`. It means
"terminal for now, outcome unconfirmed", not success.

### Finalizer delivery sequence

```mermaid
sequenceDiagram
    participant A as Agent (MCP client)
    participant M as ChatCMD MCP server
    participant H as Runtime host
    participant D as SQLite
    participant U as Web UI

    A->>M: tool call
    M->>H: call_persisted
    H->>D: tool_call event (started)
    H->>U: publish tool_call
    H-->>H: dispatch + activity guard
    H->>D: tool_result event (succeeded/failed)
    H->>U: publish tool_result
    A->>M: agent_turn_complete (final content)
    M->>H: complete_agent_turn
    H-->>H: reject if active tools / empty content
    H->>D: task=completed + assistant/status event
    H->>U: publish status
    Note over A,U: A watchdog may act only when no event,<br/>tool or subagent activity is observed for the grace period.
```

### Timeout behavior

`src/runtime_host/finalization_watchdog.rs` runs every 5 seconds. The grace period is
`CHATCMD_FINALIZATION_GRACE_SECONDS`, clamped to 30..3600 seconds, default 120.

A running task is a watchdog candidate when:

1. `tasks.updated_at_ms` is older than the cutoff;
2. the latest timeline event with a `turn_id` is older than the cutoff;
3. no in-flight tool is registered for that task/turn
   (`ActivityRegistry::has_active_turn`);
4. no subagent run is `pending`/`running` for that parent turn or child task.

When all conditions hold, the watchdog transitions the task to `interrupted` and appends
an `assistant/status` event with:

```json
{
  "tool": "agent_turn_complete",
  "status": "interrupted",
  "autoFinalized": true,
  "finalizerMissing": true,
  "reason": "finalizer_timeout"
}
```

The transition is guarded in SQL by `status='running' AND updated_at_ms<=cutoff`, so a
concurrent real finalizer wins and the watchdog rolls back instead of duplicating it.
Orphaned in-flight tool calls are reconciled afterwards with reason `finalizer_timeout`.

This is a liveness release, not proof that the agent finished. The former behavior
recorded `status=completed`, which made the task rail and the turn timeline look
successful even though no final response existed. That false-success state is removed.

### Late callback handling

Any later MCP call runs `ensure_call_identity`, which upserts the task back to `running`
unless the task was explicitly stopped. A later `agent_turn_complete` then persists the
real `completed` event. The UI ignores auto-finalized status events when looking for a
completion signal, so a late callback becomes the only completion.

A late callback from a different task/turn cannot reopen this one: task identity,
turn identity and MCP conversation binding are validated before persistence, and the
watchdog update is scoped to one task row.

A watchdog event never counts as an existing finalizer. It has
`status=interrupted`, so the completion-idempotency lookup (which requires
`status=completed`) does not block the real late callback.

### Completion idempotency

An MCP turn has at most one persisted finalizer, keyed by `taskId + turnId`:

- `src/runtime_host/persistence.rs::save_agent_event` derives the finalizer event key
  from the task and turn, not from `requestId`.
- `src/runtime_host/completion_report.rs::persist_completion_report` uses the same
  task+turn scope for the quality event and its `finalEventId`.
- `src/runtime_host/agent_lifecycle.rs` marks a second finalizer as
  `duplicate: true` in the tool result but still runs the normal path so the task ends
  `completed` instead of being left `running` by identity reopening.

The first persisted finalizer is authoritative. A retry with the same `requestId` and a
retry with a different `requestId` both collapse into the same row. Browser-final
recovery (`provider=chatgpt_web`, `completionSource=browserFinal`) is a different event
and is deliberately not collapsed into the MCP finalizer.

### Correlation rules

| Identifier | Source | Purpose |
| --- | --- | --- |
| `taskId` | MCP routing / user message | Conversation and task ownership |
| `turnId` | MCP routing / user message | One logical agent turn |
| `requestId` / `activityId` | MCP request | Tool activity and stop ownership |
| `sessionId` | MCP logical session | Session/generation routing |
| `event_id` | Persisted event | Idempotency key for timeline events |
| `subagentId` / `childTaskId` | Subagent registration | Parent/child lifecycle |

The watchdog log line carries `task_id`, `turn_id`, `session_id`, `last_activity_ms`,
`grace_ms` and `reason`.

### Root cause analysis

Confirmed from source:

- The UI text "Finalizer was not received" is produced only for an auto-finalized
  terminal status without a final response (`web/src/tasks/TaskTurnBubble.tsx`).
  Therefore the observed message proves inactivity detection, not a detected lost
  callback.
- The watchdog cannot distinguish an agent that is still generating from one that is
  gone, because model generation does not register an MCP activity. A long reasoning or
  generation pause longer than the grace period can therefore trigger it.
- The previous watchdog recorded `completed`, a success-like state, without completion
  evidence.
- The previous UI kept the turn completed after late activity in the same turn, which
  contradicted the warning text claiming the turn would reopen.

Not established without the user's runtime logs and the original task/turn rows:

- Whether the agent had actually finished and omitted the finalizer (scenario A).
- Whether the callback was lost in transport (scenario C).
- Whether the agent was still running at the moment of the watchdog (scenario D).
- Whether a stale/wrong turn id was used (scenario H).

The browser completion route is a separate, explicitly non-MCP-finalizer route and is
not silently treated as an MCP finish.

### Applied fixes

- `src/runtime_host/finalization_watchdog.rs`
  - auto-finalization now writes task status `interrupted` and event status
    `interrupted` with `autoFinalized`/`finalizerMissing`/`reason` metadata;
  - the SQL guard and late-finalizer behavior are preserved;
  - structured diagnostic fields are logged on the transition;
  - regression tests cover stale, recent, in-flight tool, active subagent,
    idempotent, already-completed and late-finalizer cases.
- `web/src/tasks/taskTimeline.ts`
  - `findCompletionSignal` ignores auto-finalized events, including legacy
    `completed` rows;
  - `findAutoFinalization` identifies the terminal auto-finalization without
    treating it as success.
- `web/src/tasks/TaskTurnBubble.tsx`
  - the missing-finalizer warning is shown for auto-finalized turns whether their
    status is `completed` or `interrupted`.
- `web/src/test/taskTimeline.test.ts`
  - coverage for interrupted auto-finalization, legacy rows, reopening after late
    activity and a real finalizer winning.
- Completion idempotency (Phase 1.2)
  - finalizer and quality events are keyed by task+turn;
  - duplicate finalizers with the same or a different `requestId` keep one response;
  - the duplicate tool result reports `duplicate: true`;
  - concurrent finalizer and watchdog execution leaves exactly one completion;
  - reconnect, repeated progress after recovery, cancellation versus completion and
    long-running execution without tool calls are covered in
    `src/runtime_host/mcp_finalizer_session_tests.rs` and
    `src/runtime_host/finalization_watchdog.rs`.

### Live verification status

A real OpenCode session against this ChatCMD MCP server was **not available** in this
workspace: the running agent session exposes OpenCode's own tools, not ChatCMD's
`agent_*` MCP tools, and no ChatCMD instance, runtime log or application database from
the original failure is present locally. Therefore the original live failure is
`UNVERIFIED`, not PASS.

What was verified instead is the real Streamable HTTP MCP path inside the test harness
(`src/runtime_host/mcp_finalizer_session_tests.rs`): a real MCP `initialize` session,
JSON-RPC `tools/call` requests, HTTP identity, the real `RuntimeHost` and SQLite.

- `agent_user_message` creates the running task/turn.
- Forcing the watchdog while the MCP session is still open marks the task
  `interrupted` and creates no final response. This reproduces the long-reasoning false
  positive: an open MCP session is not visible to the watchdog.
- A later `agent_progress` in the same session reopens the task to `running`.
- A later `agent_turn_complete` produces exactly one final response and `completed`.
- A duplicate finalizer with a new request id keeps the first persisted response.
- A retried finalizer with the same request id is idempotent (one persisted response).
- After interruption, repeated progress keeps the task running and a new transport
  session can recover the same turn.
- A stopped task is not reopened by a finalizer or the watchdog.

### MCP session-liveness determination

`crates/chatcmd-mcp/src/http_transport.rs` owns an rmcp `LocalSessionManager` whose
`sessions` map tracks initialized MCP sessions. Its default `keep_alive` is 5 minutes.
That is the only session signal in the process.

It is not currently a safe completion signal:

- The map is created inside `axum_router*` and is not exposed to `RuntimeHost`.
- Presence means "session initialized and not idle-closed", not "agent connected" or
  "agent working". A crashed client can leave a zombie session until keep-alive expiry.
- Absence is delayed by the keep-alive, and a session can serve several tasks.
- Using presence to suppress the watchdog would delay legitimate cleanup and is
  effectively a timeout extension, which this investigation explicitly avoids.

The minimum reliable solution remains: never treat inactivity as success, keep the
watchdog as a liveness release into `interrupted`, and let real late activity or a late
finalizer win.

An optional client-side heartbeat contract is safe only as a suppression signal, never
as completion: a client could send an MCP `ping` or an explicit progress lease while a
long model request is in flight, and the server could record "client contact at T" for
that task/session. The watchdog could then skip only while that lease is fresh. This
requires client support (OpenCode/ChatGPT do not send such a lease today), a bounded
lease, and the same rule that expiry releases to `interrupted` rather than success. It is
not implemented because no client currently emits it and it would not be verifiable in
this workspace.

### Regression test coverage

| Scenario | Coverage |
| --- | --- |
| Normal completion callback | Rust late-finalizer test; existing completion tests |
| Missing callback | Rust watchdog test |
| Delayed callback within grace | Recent-activity test |
| Callback after grace | Late-finalizer test |
| Duplicate callbacks | MCP integration: first-wins with a new request id; idempotent with the same request id |
| Concurrent completion and watchdog | Rust race test: one completion, at most one auto event |
| Agent cancellation | MCP integration: stopped task is not reopened; existing stop tests |
| Agent process crash | Lease/worker-restart expiry (existing subagent watchdog) |
| Transport disconnection | Not directly simulated |
| Idle but still-running agent | MCP integration reproduces the watchdog interruption while the session is open; documented limitation |
| Parent/subagent ordering | Active-subagent test + existing subagent suite |
| Missing final report | Subagent browser recovery (existing) |
| Reopening after late activity | Web reopen test; MCP repeated-progress test |
| Unsupported callback routes | Browser-final route documented above |
| Stale callback from another request | Existing identity/binding tests |
| Refresh/reconnect during execution | MCP reconnect-after-interruption test |

### Unresolved client-side dependencies

- An in-flight model generation is not visible to the runtime host. A longer grace
  period reduces false positives but is not the fix; a durable MCP session liveness
  signal would be required to distinguish "thinking" from "disconnected".
- The external agent must call `agent_turn_complete` as its last MCP call. ChatCMD
  cannot manufacture that callback.
- Browser children on the ChatGPT web route can only be recovered from qualifying
  settled browser evidence; without that evidence the run remains unconfirmed.
- Live end-to-end verification of the original failure was not performed in this
  change. The result is `FIXED BUT LIVE UNVERIFIED`.

## Windows command resolution

Confirmed defect: `command_run` passed the requested executable directly to
`std::process::Command`. On Windows, `CreateProcess` appends only `.exe` to an
extensionless name, so common tooling installed as `npm.cmd` failed with
`terminalState=spawnFailed` while `npm.cmd` worked.

Fix in `crates/chatcmd-runtime/src/command_runner_support.rs`:

- Bare names are resolved through the process `PATH` and `PATHEXT` on Windows.
- Only `.com`, `.exe`, `.bat` and `.cmd` are considered; `.js`/`.vbs` are not
  silently routed to another interpreter.
- The current directory is never searched implicitly, including empty `PATH`
  entries.
- An explicit path with an extension is left unchanged. An explicit path without
  one is resolved next to its parent.
- Arguments still go through `Command::args`, never through a concatenated shell
  string.
- Non-Windows behavior is unchanged.

Tests cover `npm.cmd`-style resolution, PATHEXT ordering, unsupported formats,
missing names, directories named like executables, spaces, Unicode, quoted PATH
entries, explicit paths, and real `.cmd` execution with space/Unicode argument
boundaries.

## Filesystem error quality

- `fs_read_text` on a missing file returns `not_found`. This is expected and was
  not changed.
- `fs_write_text` does not create parent directories. It now keeps the
  `not_found` code but names the missing parent and the safe next action
  (`fs_create_directory`) instead of returning only the OS message. A regression
  test verifies the parent is not created implicitly.
- `fs_replace_text` keeps its existing `FsEntry` fields and adds only
  `operation=replaceText` and `occurrencesReplaced`. No existing field changed.

## User-message synchronization is a trust contract

`user_message_sync_required` is raised when a non-`agent_user_message` MCP call
has no persisted user message for the same task and turn
(`src/runtime_host/user_message.rs::ensure_user_message_synced`). Browser
observations do not count as MCP synchronization.

This is intentional: Agent-generated text must not impersonate the user's
message. The OpenCode host does not automatically supply the authoritative
current user message, so the agent must call `agent_user_message` first with the
exact message. The runtime logs task, turn and tool at the rejection point. The
guard was not weakened and no message was fabricated.

## Browser fallback startup evidence

`extensionFallback` is a queued browser route, not a started worker.
`workerStarted=false` and `workerId=null` are accurate until the browser child
claims MCP and synchronizes its marker. A tab opening, prompt insertion or
browser answer alone does not set `workerStarted=true`. Browser-final recovery
requires a settled answer, valid conversation identity, one canonical delegated
turn and no active tool or descendant, and it records
`mcpFinalizerReceived=false`. No worker identity or completion callback is
invented.

## Structured operational diagnostics (Phase 2.1)

Diagnostics are persisted in `telemetry_events` (migration 0027) and shown in the
Diagnostics Center. Classification comes from the error contract or an explicit
lifecycle event; it is not a claim that the root cause is confirmed.

| Category | Recorded when |
| --- | --- |
| `MCP_TRANSPORT` | Reserved for transport-level failures |
| `TOOL_DISCOVERY` | Reserved for catalog/discovery failures |
| `SCHEMA_VALIDATION` | Reserved for argument/schema rejection |
| `AUTHORIZATION` | unauthorized, policy denied, origin denied, approval denied |
| `WORKSPACE_RESOLUTION` | project folder or path scope errors |
| `FILESYSTEM` | filesystem tool errors (missing file is a normal client error) |
| `WINDOWS_RUNTIME` | `command_run` spawn failure on Windows |
| `PTY_RUNTIME` | shell/process/terminal errors and timeouts |
| `AGENT_DISPATCH` | active tools, missing final content, cancellation, subagent lease |
| `SUBAGENT_STARTUP` | unclaimed or expired subagent runs |
| `BROWSER_EXTENSION` | browser fallback timeout or missing browser claim |
| `USER_MESSAGE_SYNC` | a non-`agent_user_message` call before synchronization |
| `FINALIZER_MISSING` | Reserved for explicit finalizer-missing diagnostics |
| `WATCHDOG_INTERRUPTION` | inactivity release of a running turn |
| `DATABASE` | storage errors |
| `WEB_UI` | Reserved for UI-originated diagnostics |
| `EXTERNAL_CLIENT` | Reserved for host/client limitations |
| `UNKNOWN` | No more specific classification |

Recorded sources in this phase:

- every persisted MCP tool call (success, failure, timeout, cancellation);
- watchdog inactivity interruption;
- user-message synchronization rejection;
- Windows command spawn failure;
- expired or unclaimed subagent runs.

A tool failure record contains the bounded error message and code, but not raw
arguments, file content or a stack trace. `retryable` is populated only where the
error contract makes it clear; otherwise it is null.

The Diagnostics Center treats missing files and stopped tasks as normal client
outcomes, not internal defects. Percentiles are shown only from at least 20 raw
samples.
