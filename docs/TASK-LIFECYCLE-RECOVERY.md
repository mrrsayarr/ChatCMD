# Task lifecycle recovery

Date: 2026-12-13

## Finalizer timeout recovery

The finalization watchdog scans running tasks after the configured inactivity grace period (120 seconds by default, clamped to 30–3,600 seconds). It skips a task when its latest timeline event is recent, the in-memory activity registry reports an active call for that turn, or the turn still has active subagent work.

When those checks find no activity, the watchdog uses a conditional database update so it only changes a task that is still running and still stale. In one transaction it:

- marks the task `interrupted` and clears `active_session_id`;
- marks its starting or running `task_sessions` and corresponding `terminal_sessions` interrupted, setting the terminal close time;
- writes one status event with `finalizerMissing=true` and reason `finalizer_timeout`.

This records a missing callback as interruption; inactivity is not evidence of successful completion. A later valid finalizer can still complete the task. Repeated watchdog scans do not add another timeout event because the task is no longer running. If another transition wins the conditional update, this timeout path writes no event.

## Stale tasks without turn events

Running tasks with no timeline event carrying a turn ID are recovered as stale task records, not as timed-out turns. Recovery uses keyset pages of 100 rows ordered by the persisted `updated_at_ms` and task ID, so missing-turn rows and skipped rows cannot hold the first page in front of later candidates. The page cursor advances even when a task is protected and skipped.

The task is interrupted only if the conditional database update still sees it running and stale, with no newer timeline event, no turn event, no pending approval or plan question, no pending/running child, no active browser request, and no starting/running terminal session. An in-memory task activity also blocks recovery. An active session pointer is cleared only when it matches a non-live terminal session owned by the same task, or when it matches an old running `task_sessions` row for the same MCP task generation. Unknown or foreign session ownership is left untouched. The transaction interrupts stale `task_sessions` rows, clears the task pointer, writes a status event with `turn_id=null` and emits `WATCHDOG_INTERRUPTION` with `stale_task_without_turn`. It does not invent a turn ID or claim a finalizer was missing.

The watchdog expires stale worker leases once before scanning a task batch; it does not repeat that operation for every candidate. A live terminal session protects both turn-based timeout recovery and no-turn task recovery.

```mermaid
stateDiagram-v2
    [*] --> running
    running --> running: recent event, active call, or active child
    running --> interrupted: stale, no active work, finalizer missing
    interrupted --> completed: valid late finalizer
    running --> completed: valid finalizer
    running --> interrupted: stale task, no turn events, ownership and activity checks pass
```

## Worker lease recovery

The subagent watchdog expires a running lease only after rechecking the stored deadline, hard runtime deadline, worker identity, and attempt in its conditional write. A heartbeat that renews the lease before that write prevents an old watchdog snapshot from timing out the current worker. Expired child work is reported as timed out and its child task/session is interrupted; this does not mark the parent task completed.

## Evidence and coverage

The lead reported read-only production evidence of a task interrupted by finalizer timeout while `active_session_id` remained set and its `task_sessions` row remained `running`. The focused regression reproduced the stale session pointer before the fix. It now checks the task pointer plus both task and terminal session status after recovery.

Focused verification on 2026-12-13:

- `finalization_watchdog::tests`: 10 passed;
- `subagent_tests::lifecycle::`: 5 passed;
- `subagent_tests::regression::renewed_lease_wins_against_a_watchdog_using_an_old_snapshot`: 1 passed.

The separate report of a phantom running task created around an unsynchronized `fs_list` request is being handled in task identity/creation work. This change does not address or claim to fix it. No live production database was read or changed as part of this implementation, and live OpenCode/Codex acceptance remains unverified here.

## Browser-backed turns (Phase 2.6.2)

The turn-based watchdog path previously checked in-flight MCP tools, subagents
and terminal sessions, but not an active ChatGPT browser bridge request. A
browser-backed model can reason for longer than the grace period without writing
an MCP timeline event, so a live browser turn could be released as
`interrupted`.

The fix mirrors the existing no-turn protection: a task is skipped while
`chatgpt_bridge_requests` has `queued`, `running` or `stop_requested` for the
task or its active conversation. The bridge request is an existing authoritative
route signal; it is not treated as proof of model reasoning and does not change
the timeout.

Reproduction: `active_browser_request_prevents_turn_interruption` failed before
the fix (`left: interrupted`, `right: running`), passes after it, and still
verifies that the same task is released as `interrupted` once the browser
request is terminal. The added check runs once per stale candidate per 5-second
watchdog pass and uses the existing bridge-request indexes.

Long-running MCP model reasoning without tool calls still has no reliable
transport-neutral activity signal. That case keeps the bounded recoverable state:
the task is released as `interrupted`, never as success, and a late finalizer or
reconnect can recover it.
