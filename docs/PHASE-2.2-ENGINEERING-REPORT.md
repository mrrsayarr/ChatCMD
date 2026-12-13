# Phase 2.2 engineering report

2026-12-12 · **PARTIAL** · int04/ChatCmd · main at e604ac8cb53322082887f97efdcdd647193de768. The checkout already contained substantial tracked and untracked Phase 2 work. No reset, commit, release or production restart.

[Lifecycle](SUBAGENT-LIFECYCLE.md) · [Finalizers](FINALIZER-RELIABILITY.md) · [MCP reproduction](MCP-INTEGRATION-VALIDATION.md) · [Previous evidence](PHASE-2.1.1-LIVE-TEST-REPORT.md)

## Findings and implementation

| Area | Reproduction and change |
|---|---|
| Reservation | A deferred WAL read followed by a concurrent write and read-to-write upgrade returned SQLite 517. Registration now takes BEGIN IMMEDIATE before the duplicate lookup. A trigger-induced run insert error rolled back the child. Two concurrent identical retries returned one child alongside a distinct second reservation. The original incident's database code is unknown. |
| Early browser answer | The first completed callback advanced the fallback attempt even with a settled candidate. A persisted first-seen window now allows same-attempt MCP synchronization. Two HTTP callbacks before claim retained attempt 1. This reproduces a failure path, not the historical tab's cause. |
| Disconnected worker | A settled browser candidate with an expired lease previously completed in a regression test. The server now refuses that transition. The normal watchdog and heartbeat rules remain. |
| Partial failure | A trigger failing the task update left the run failed while its child remained pending. Started, retry and exhausted transitions now share a transaction with identity persistence and any terminal task update. |
| Pending recovery | The old bridge filtered out entries without URLs. The new optional unclaimedDispatch field identifies requested entries without a heartbeat. Readiness, online recovery, focus and bounded polling allow rediscovery. A missing ACK does not create a worker. |
| Diagnostics and compact | Exact diagnostics routes override the file server's forced 404. Unrelated fallback behavior is unchanged. Compact tests selected Vietnamese while asserting English. The harness uses consistent labels and retains its behavior assertions. |

## Execution identity and ownership

Lead requested gpt-6.3-astra, available in the host catalog. The root session did not provide an independently attested model field. Host-native spawn_agent accepted explicit gpt-6-luna, medium, for /root/reservation, /root/compact and /root/diagnostics. All three returned results. These are the host's task identifiers. Separate numeric worker IDs and provider billing were unavailable. The lead reviewed and integrated the changes, tightened the 517 assertion and added real registration rollback and parallel retry coverage. No ChatCMD model was selected for the scripted workers.

- Reservation worker and lead: `src/runtime_host/subagents/registration.rs`, `src/runtime_host/subagent_tests.rs`, `src/runtime_host/subagent_tests/reservation_race.rs`.
- Compact worker: `web/src/test/compactUi.test.tsx`. Diagnostics worker: `src/main.rs`, `src/spa.rs`.
- Lead: `src/api/subagent_fallback{,_tests}.rs`, `src/api/subagent_browser_completion{,_tests,_guard_tests}.rs`, `web/src/api.ts`, `web/src/tasks/GlobalSubagentFallbackBridge.tsx`, `web/src/test/subagentBridge.test.tsx`, `scripts/phase22-{live,opencode,browser}.cjs` and the four linked Phase 2.2 documents including this report.

## Acceptance evidence

Final isolated parent task-chat-fe95fa72-80c8-5a2a-af23-5c0d94721295. The worker boot-6bc25e64-c817-4f41-a8b2-30f82a97b8cd owned both runs on attempt 1 after synchronization. The pending responses had no worker ID. Requested and verified model were both absent. No Chrome child tab ID existed.

| Run | Child task |
|---|---|
| subagent-4bd6a597-d358-5f41-9e1e-13efb618d8c8 | task-subagent-4bd6a597-d358-5f41-9e1e-13efb618d8c8 |
| subagent-657560c5-7245-5bbb-b5a6-827b1efab7b9 | task-subagent-657560c5-7245-5bbb-b5a6-827b1efab7b9 |

| Scenarios | Evidence and result |
|---|---|
| 1–4 single, pair, concurrency, duplicate | PASS for runtime registration and scripted HTTP clients. Two pending runs, same ID on retry. |
| 5 reservation failure | PASS isolated SQLite rollback and subsequent duplicate/independent registration. |
| 6–7 early and duplicate response | PASS synthetic HTTP callbacks and deterministic concurrent final tests. Live ChatGPT DOM BLOCKED. |
| 8–11 authorized tool, report, receipt, resume | PASS scripted HTTP workers read a fixture. Parent matched both exact reports by ID, then ran npm --version and finalized. |
| 12–14 delayed, missing, duplicate finalizer | PASS isolated watchdog, browser candidate and late-finalizer tests. HTTP duplicate calls retained one report per child. Real browser missing callback BLOCKED. |
| 15–16 disconnect and reconnect | PARTIAL. Expired lease, old boot reconciliation and React recovery tested. No signed-in tab disconnect or extension reconnect. |
| 17 restart | PASS completed SQLite records across actual restart. Active owner loss covered deterministically. |
| 18–20 authorization, single-agent, filesystem and command | PASS two expected policy_denied responses, approved reads and command, single OpenCode turn and existing Windows shell tests. |

## Timing

Elapsed HTTP milliseconds, including transport. One run of the existing debug binary gave starts 130/151, child synchronization 131/103, first finalizers 136/164 and parent wait 147. Three isolated new-build runs gave starts 93/98, 122/126, 147/201, child synchronization 69–172, first finalizers 74–145 and wait 85/124/130. Builds, machine load and fixture versions differ. No speedup claim.

In the final expanded run starts were 94/100 ms, duplicate 77 ms, child synchronization 69/83 ms, first finalizers 76/54 ms, wait 52 ms, resumed command 648 ms. SQLite creation-to-claim was 417/1351 ms with serial scripted claimants. The early candidate preceded claim by 321 ms. These are not isolated reservation or Chrome dispatch ACK measurements. Live browser startup, callback loss recovery and external model reasoning latency remain unmeasured.

## Regression and Phase 2.1.1 matrix

| Previous gap | Phase 2.2 outcome |
|---|---|
| OpenCode LEVEL 5 blocked | Real CLI transport and same-turn tools PASS with scripted loopback provider. Hosted inference and autonomous delegation unverified. |
| Browser child pending | HTTP claim and reports PASS with scripted clients. Actual signed-in browser path BLOCKED. |
| 13 Compact failures | 38 focused tests and entire web suite PASS, 273 tests. Production build passed with chunk warning. |
| Windows symlink 1314 | BLOCKED. Root manifest and two Git index safety fixtures lack symlink creation privilege. No elevation or skips added. |
| Diagnostics 404 | PASS exact route, Rust tests and fresh Chrome navigation. |
| Loading and download unobserved | PASS disposable Chrome with gated telemetry and verified downloaded JSON. |

Rust binary 339 passed, 1 ignored. MCP library 84 passed, 2 ignored. Storage suite passed. Extension 232 passed. The wider runtime run was not green. A dropped-request reuse assertion passed alone on rerun. Two reproducible Git failures remain in adversarial_filesystem (staging versus commitHooksIncluded) and git_commit_scope (all accepted an unstaged/untracked fixture). No Git semantics were changed. Nine already modified files outside this phase exceeded the 500-line limit at audit. Phase 2.2 authored sources are within the limit.

The default binary was locked (Windows error 5). Validation used a separate build directory. The running user application and installed browser extension were not replaced. No credentials, conversation text or access links are included here.
