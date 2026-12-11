# Phase 2 engineering report

## Environment

- Model: SubQ Savant 1.4 Free (as selected).
- Repository: `C:\Users\msy\Documents\ChatCMD`.
- Branch / HEAD: `main` / `e604ac8` (merge PR #30).
- Worktree: dirty on entry (73 entries, including earlier user work and the
  finalizer fixes). Nothing was stashed, reset or discarded.
- Checkpoint: `C:\Users\msy\AppData\Local\Temp\opencode\chatcmd-checkpoint-20261211-223846`
  contains `tracked.patch`, `status.txt` and a `worktree.tar.gz` excluding
  `.git`, `target`, `node_modules`, `dist` and `logs`.
- Toolchain: rustc/cargo 1.100.1, Node 26.13.1, npm 11.20.0, git 2.56.1.
- Running application: not available in this workspace; no live ChatCMD
  instance or original runtime logs/database were present.

## Baseline tests

| Suite | Baseline | Final |
| --- | --- | --- |
| Rust main binary | 319 passed, 0 failed, 1 ignored | 320 passed, 0 failed, 1 ignored |
| Rust `chatcmd-runtime` | not run at baseline | 148 passed, 1 failed, 2 ignored |
| Web suite | 251 passed, 13 failed (compactUi baseline) | 253 passed, 13 failed (same baseline) |
| TypeScript | clean | clean |
| Web production build | not run at baseline | success (existing chunk-size warning) |

The `chatcmd-runtime` failure is
`project_context::tests::root_manifest_symlink_is_skipped_without_reading_or_hashing_external_content`
at `project_context_tests.rs:346`: Windows returned error 1314, "a required
privilege is not held by the client" while creating a symlink. It is an
environment limitation (Developer Mode/administrator privilege), not related to
the changed modules.

The 13 web failures are in `src/test/compactUi.test.tsx` and were reproduced
with this phase's web changes removed.

## Delivered

### 1. Windows executable resolution

Confirmed defect: `command_run` used `Command::new(executable)` directly, so
`npm` failed on Windows even though `npm.cmd` existed. `CreateProcess` only
appends `.exe` to an extensionless name.

Fix: `resolve_executable` in
`crates/chatcmd-runtime/src/command_runner_support.rs` resolves bare names
through `PATH` + `PATHEXT`, limited to `.com/.exe/.bat/.cmd`, never searching the
current directory implicitly. Explicit paths with extensions are unchanged;
extensionless explicit paths resolve next to their parent. Argument boundaries
are preserved through `Command::args`. Linux behavior is unchanged.

Tests: 9 deterministic resolver tests plus a real `.cmd` execution test with
space and Unicode arguments.

### 2. Filesystem error quality and response consistency

- Missing parent on `fs_write_text`: keeps code `not_found`, now names the
  parent and `fs_create_directory`. The parent is not created implicitly.
- Missing file on `fs_read_text`: unchanged, expected `not_found`.
- `fs_replace_text`: existing `FsEntry` fields preserved; additive
  `operation=replaceText` and `occurrencesReplaced`.

Tests: missing-parent regression in
`crates/chatcmd-runtime/tests/adversarial_filesystem.rs`; replace metadata test
in `src/runtime_host/filesystem_dispatch.rs`.

### 3. MCP performance surface

The existing `ToolTelemetryRegistry` snapshot is now rendered in the web app at
Settings -> Data -> MCP performance. It shows real calls, statuses, average and
max latency, retries, truncations, active operations and projection/lease
counters. It states that data is in-memory since process start and is not billing
data. There is no fake chart and no invented p95.

Tests: `web/src/test/toolTelemetry.test.ts` (2), plus the existing 16
`taskTimeline` tests. TypeScript and the production build pass.

### 4. Finalizer invariants verified

The earlier task+turn idempotency remains in place and is exercised through real
Streamable HTTP MCP sessions: interruption then late progress, late finalizer,
reconnect, duplicate finalizer with the same and a different request ID,
concurrent finalizer/watchdog, and stopped tasks.

## Not delivered (deferred)

- SQLite telemetry persistence, retention and aggregation.
- Token Analytics page: no authoritative token source exists on the MCP route.
- Persisted Error Center: no structured diagnostic table was added.
- Full Agent Monitor page: task/subagent data exists, but the dedicated UI and
  timeline aggregation were not built.
- Browser fallback live verification: no real browser child execution was
  available in this workspace.

These are deferred rather than claimed complete. No partially wired route or
unfinished migration was left behind.

## Root cause analysis of the observed SIGNAL errors

| Observed | Class | Cause | Action |
| --- | --- | --- | --- |
| `user_message_sync_required` | Intentional trust contract | Host does not supply the authoritative user message; agent must call `agent_user_message` first | No bypass; diagnostic already logs task/turn/tool |
| `npm` not found, `npm.cmd` works | Confirmed Windows defect | No PATHEXT resolution | Fixed and tested |
| `fs_write_text` parent `not_found` | Expected non-recursive contract | Parent directory absent | Actionable message added; no implicit creation |
| `fs_read_text` missing file `not_found` | Expected | File absent | Unchanged |
| `fs_replace_text` response differs | Consistency gap | Legacy `FsEntry` result | Additive metadata only |
| Browser fallback `workerStarted=false` | Expected for `extensionFallback` | Child has not claimed MCP yet | No fake worker ID; guarded recovery preserved |

## MCP integration levels

- LEVEL 1 unit tests: yes.
- LEVEL 2 module integration: yes.
- LEVEL 3 real HTTP MCP protocol: yes, in-process Streamable HTTP sessions with
  the real `RuntimeHost`.
- LEVEL 4 real ChatCMD runtime: yes within the test host and isolated SQLite.
- LEVEL 5 real external OpenCode + browser extension: **not available**.

## Security

- MCP authentication, origin checks, workspace authorization, approval grants
  and tool allowlists were not changed or disabled.
- Windows resolution searches only the trusted process `PATH`; it does not add
  current-directory lookup and does not resolve `.js`/`.vbs` to another
  interpreter.
- Telemetry remains local-only and redacted; no raw arguments or secrets are
  stored or exported.
- No new network surface or external telemetry provider was added.

## Verdicts

| Area | Verdict |
| --- | --- |
| ChatCMD MCP tool reliability | PARTIAL (Windows fix verified; live OpenCode unverified) |
| Agent/subagent reliability | PARTIAL (guards and tests verified; browser live path unverified) |
| Finalizer correctness | PASS at runtime/test level; live OpenCode UNVERIFIED |
| Token analytics accuracy | BLOCKED (no authoritative usage source) |
| Error diagnostics | PARTIAL (actionable errors + existing logs; no structured Error Center) |
| MCP performance monitoring | PARTIAL (real in-memory metrics + UI; no persistence/p95) |
| UI/UX quality | PARTIAL (one real view added; responsive/a11y viewport checks unverified) |
| Data migration safety | PASS (no migration added) |

No commit, push or deploy was performed.
