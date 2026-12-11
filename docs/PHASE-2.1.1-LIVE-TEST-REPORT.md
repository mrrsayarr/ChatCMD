# Phase 2.1.1 live test report

Date: 2026-12-11. Model: SubQ Savant 1.4 Free.
Repository: `C:\Users\msy\Documents\ChatCMD` (branch `main`, HEAD `e604ac8`).

## Test environment

- Binary: `target\debug\chat-cmd-client.exe`, version 0.1.0.
- Isolated root: `C:\Users\msy\AppData\Local\Temp\opencode\chatcmd-live-20261211-233759`.
- Isolated database: `<root>\data\chatcmd.db`; isolated workspace `<root>\workspace`;
  isolated log path; port **18080**; bind `127.0.0.1`.
- The user's production database was never opened or modified.
- GUI auth was configured in the isolated database only. The MCP agent token was
  created through the local API and was never printed in this report.
- OpenCode itself cannot see ChatCMD's `agent_*` tools in this session, so the
  MCP client was a separate Node process speaking real Streamable HTTP JSON-RPC.

## Runtime startup

| Check | Result |
| --- | --- |
| Process started with standard user privileges | PASS |
| `/ping` | PASS `{"pong":true,"service":"ChatCMD"}` |
| `/api/health` | PASS |
| `/api/info` | PASS version 0.1.0 |
| Database created in isolated path | PASS |
| Schema version 27 (API overview + direct SQLite) | PASS |
| Diagnostics API registered | PASS |
| No WARN/ERROR in server stdout during the run | PASS |

## MCP connection levels

- LEVEL 3 (real HTTP MCP protocol): **PASS**
- LEVEL 4 (running ChatCMD integration): **PASS**
- LEVEL 5 (external OpenCode + ChatCMD): **BLOCKED** in this session; OpenCode
  does not expose ChatCMD `agent_*` tools here and no ChatGPT/browser extension
  child is connected.

## Live MCP calls (real session, real runtime)

| Call | Result |
| --- | --- |
| `initialize` + `notifications/initialized` | PASS |
| `agent_user_message` | PASS, task/turn synchronized |
| `fs_write_text` | PASS, `committed=true`, 10 bytes |
| `fs_read_text` | PASS, content `hello live` |
| `command_run` executable `npm` | PASS, `terminalState=exited`, exit 0, npm 11.20.0 |
| `fs_read_text` missing file | PASS as expected client error, `not_found` |
| Success after the error | PASS |
| 100 sequential calls | PASS, avg 55.1 ms, max 67.1 ms |
| 10 concurrent calls | PASS, 0 failed, avg 190.0 ms, max 205.3 ms |
| Duplicate finalizer, different request IDs | PASS, second result `duplicate=true` |

`npm` resolution proves the Windows PATH/PATHEXT fix on the live binary.

## Persisted telemetry and finalizer

- Telemetry rows: 120; API summary calls 120, success 117, failure 3,
  timeout 0, error rate 2.5%. The 3 failures are the expected missing-file error
  and two earlier setup rejections.
- `fs_read_text`: 113 calls, p95 36 ms with 113 samples.
- Tools with fewer than 20 samples show `p95 unavailable`, not an estimate.
- Diagnostics summary: 3. Events API total 120, queue drops 0.
- Originating task: `completed`; MCP completion events **1**; auto-finalized
  events **0**; quality events **1**; final content `final answer one`. Two
  finalizer calls with different request IDs produced one authoritative
  completion.

## Persistence across graceful restart

The application was stopped through `POST /api/local/system/exit` (`{"closing":true}`),
then restarted against the same isolated database.

| Fingerprint | Before | After restart | Equal |
| --- | --- | --- | --- |
| Telemetry row count | 120 | 120 | YES |
| Min occurred_at_ms | 1797021685459 | same | YES |
| Max occurred_at_ms | 1797021764531 | same | YES |
| Sum duration_ms | 61581 | same | YES |
| SHA-256 of sorted event IDs | c03a3b… | same | YES |
| Completion event ID | agent-event-13c018bd… | same | YES |
| Quality event ID | completion-quality-0ccc39be… | same | YES |

API after restart also returned 120 calls / 117 success / 3 failure.

## Migration v26 → v27

Added `crates/chatcmd-storage/tests/telemetry_migration.rs` and ran it against the
real migrator:

- install schema 26 only, seed device/agent/task/setting;
- open with `SqliteRepository::open` and apply 0027;
- existing task and setting preserved;
- `telemetry_events` exists with the six expected indexes;
- a telemetry row survives reopen;
- `_sqlx_migrations` contains version 27 exactly once;
- existing task query still works.

Result: **PASS**.

## Diagnostics UI (real browser, Playwright MCP)

Opened `http://127.0.0.1:18080/diagnostics` in a real browser session.

| Check | Result |
| --- | --- |
| Navigation from the function rail | PASS |
| Real API data (120 calls, 2.5% error, 3 diagnostics) | PASS |
| Severity filter `error` | PASS, 3 events |
| Category filter `FILESYSTEM` | PASS, 1 event |
| Search with no match | PASS, 0 events + empty state |
| Pagination | PASS, page 1 → 2 of 3, 50 rows |
| Details panel | PASS, opened by keyboard Enter |
| Details fields | PASS, 14 fields incl. task/turn/request/provenance |
| Task correlation link | PASS, `/tasks/<taskId>` |
| Copy / export buttons present | PASS (actual download not executed) |
| Error state (simulated API failure) | PASS, `Local API is unavailable…`, recovered afterwards |
| Loading state | NOT CAPTURED |
| Console errors | 1 on deep link: `/diagnostics` returns HTTP 404 while the SPA still renders; 401s appeared while logged out |

### Responsive and overflow

Measured `document.documentElement.scrollWidth` against `window.innerWidth`:

| Viewport | Before fix | After fix |
| --- | --- | --- |
| 1440×900 | 1498 > 1440, overflow | 1430 ≤ 1440, PASS |
| 768×900 | 758 ≤ 768, PASS | 758 ≤ 768, PASS |
| 390×844 | 698 > 390, overflow | 380 ≤ 390, PASS |

The overflow was a real CSS defect: the diagnostics table and search controls were
grid items with `min-width:auto`. The fix adds `min-width:0` to the diagnostics
layout chain and lets the search input shrink. This is the only production source
change made during live testing; it was re-verified in the browser and the web
production build was rerun.

The mobile function rail renders seven equal columns at 768 and 390 px.

## Agent / subagent live route

- `agent_subagent_start` returned `dispatchMode=extensionFallback`,
  `dispatchRoute=extensionFallback`, `workerStarted=false`, `workerId=null`,
  `status=pending`, `fallbackRequested=true`, `fallbackAttempt=1`.
- `agent_subagent_wait` with a 2 s timeout returned `allFinished=false`,
  `pendingCount=1`.
- Persisted run: `status=pending`, `fallback_state=requested`, `worker_id=null`,
  `attempt=0`, `lease_expires_at_ms=null`, `started_at_ms=null`,
  `terminal_reason=null`; child task `pending`.

This reproduces the SIGNAL observation exactly and confirms that it is an honest
queued browser fallback, not a started worker. Actual child execution is
**BLOCKED**: no browser extension, no connected ChatGPT app and no MCP sampling
host are available in this environment. The 180 s extension-unclaimed timeout
was not waited out.

## Security

| Check | Result |
| --- | --- |
| No management header, no cookie | 403 |
| Management header, no cookie | 401 |
| Invalid GUI cookie | 401 |
| Invalid MCP path token | 401 |
| MCP token in server logs | NOT FOUND |
| GUI password in server logs | NOT FOUND |
| MCP token / Bearer / Authorization in telemetry API output | NOT FOUND |
| Redaction of fake secrets | Unit test PASS |
| Isolated test database | PASS |

## Stress and volume

- 10,000 synthetic diagnostic rows inserted into the isolated database.
- Events API total 10,120; pages 1, 100 and 200 each returned 50 rows.
- Latency: 116 ms (first/cold), 21 ms, 23 ms.
- Synthetic rows were deleted afterwards; no user data was touched.
- Telemetry queue saturation is covered by a deterministic Rust test: 600
  records into a 512-slot queue without a writer drops at least 88 and never
  blocks the caller.

## Baseline regressions

| Suite | Result |
| --- | --- |
| `cargo test --bin chat-cmd-client` | 333 passed, 0 failed, 1 ignored |
| `cargo test -p chatcmd-runtime` | 148 passed, 1 failed (Windows symlink privilege), 2 ignored |
| `cargo test -p chatcmd-storage` | all passed (incl. the new v26→v27 test) |
| Web suite | 259 passed, 13 failed (`compactUi` baseline) |
| `tsc -b` | PASS |
| Web production build | PASS (existing chunk-size warning) |

## Exact failures and blockers

1. **LEVEL 5 OpenCode integration** — BLOCKED: ChatCMD `agent_*` tools are not
   exposed in this OpenCode session.
2. **Browser child execution** — BLOCKED: no browser extension / connected
   ChatGPT app; the run stays pending by design.
3. **`compactUi.test.tsx`** (13) — pre-existing web baseline failures, unrelated
   to this phase.
4. **`project_context` symlink test** (1) — Windows privilege 1314, environment
   limitation.
5. **Deep link HTTP status** — `/diagnostics` is served with HTTP 404 while the
   SPA renders. Minor static-serving issue; not fixed in this phase.
6. **Loading state** was not captured in the browser; export download was not
   executed.

## Proposed fixes

- Consider returning HTTP 200 for SPA fallback routes.
- Add a client-side progress lease for long model reasoning.
- Repair or replace the `compactUi` tests separately.
- Run the symlink test with Developer Mode or mark it privileged.

## Overall verdict

Live MCP/runtime/persistence/migration/UI verification is **PASS** for the
available levels. External OpenCode + browser-child execution remains
**BLOCKED**. Overall: **PARTIAL**.
