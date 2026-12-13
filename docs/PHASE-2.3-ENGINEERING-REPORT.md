# ChatCMD Phase 2.3 engineering report

2026-12-12 · Windows · main · e604ac8cb53322082887f97efdcdd647193de768

**Implementation and scoped verification PASS. Live browser-backed delegation PARTIAL.** The starting tree included 133 changed or untracked paths and existing Phase 2.2 work. This report describes the phase delta. No commit, push, deployment, running executable replacement or schema upgrade was performed.

## Before and after

The previous page queried summary and event data. The existing SQLite schema, runtime timer, bounded writer, GUI authentication and realtime connection now serve a five-section center. Health and timeline are additional local reads. The extension can report a numeric tab ID on accepted startup and answer a read-only status probe. No new polling service or identifier namespace was introduced.

Host-native gpt-6-luna workers handled initial timeline queries and tests (/root/timeline23), profiler UI and tests (/root/profiler23), and independent aggregation fixtures and review (/root/verify23). The lead integrated and tested the changes, including route filtering, sibling isolation, nullable tab IDs and timeout accounting. The selected lead model could not be independently attested from execution records. No ChatCMD child authored source.

## Phase file map

Paths are relative to the repository. “Extended” includes existing local files that Git still reports as untracked.

| Area | Added | Extended |
| --- | --- | --- |
| Runtime | src/operational_telemetry/queries.rs | src/operational_telemetry.rs, src/runtime_host/telemetry_persistence.rs, src/runtime_host/subagents/registration.rs |
| Local API | src/api/diagnostics_health.rs, diagnostics_timeline.rs in the same directory | src/api/mod.rs, routes.rs, telemetry.rs, subagent_fallback.rs |
| Bridge | — | chatgpt-extension/background.js, background-tabs.js, background-io.js, web/src/chatgptBridge.ts |
| UI | web/src/pages/DiagnosticEvidence.tsx, DiagnosticsCenter.css, DiagnosticsProfiler.tsx and .css, DiagnosticsTimeline.tsx, useDiagnosticUpdates.ts | web/src/pages/DiagnosticsPage.tsx, diagnosticsData.ts, web/src/api.ts |
| Verification | src/api/diagnostics_profiler_tests.rs, diagnostics_timeline_tests.rs, web/src/test/diagnosticsCenter.test.tsx, diagnosticsProfiler.test.tsx, scripts/phase23-checks.cjs | src/api/subagent_fallback_tests.rs, subagent_browser_completion_tests.rs, src/runtime_host/subagent_tests/reservation_race.rs, scripts/phase22-live.cjs |
| Guides | [Architecture](DIAGNOSTICS-ARCHITECTURE.md), [Events](OBSERVABILITY-EVENTS.md), [Profiling](PERFORMANCE-PROFILING.md), this report | [Troubleshooting](TROUBLESHOOTING.md) |

## Reproduction

Use Node 24+, installed project dependencies, Chrome, the Rust toolchain and playwright-core under target/phase22-browser/node_modules. Use a dedicated build directory. The harness starts its own loopback process and creates synthetic workspace, database, log and screenshot files under target/phase23-*.

```powershell
npm --prefix web test -- --run
npm --prefix web run build
node --test "chatgpt-extension/*.test.cjs"
cargo test --bin chat-cmd-client --target-dir target/phase22-build --config profile.dev.debug=0
cargo build --bin chat-cmd-client --target-dir target/phase22-build --config profile.dev.debug=0
node scripts/phase22-live.cjs target/phase22-build/debug/chat-cmd-client.exe --diagnostics --browser
```

| Evidence | Result |
| --- | --- |
| Rust application binary | 345 passed, 0 failed, 1 manual contentRef benchmark ignored. Includes rollback evidence, pending fallback, finalization, sibling correlation, health, empty and 10,000-row aggregates. |
| Web | 43 suites, 278 tests passed. Synthetic secrets and private paths excluded from copy and export. Timer cleanup and reconnect tested. TypeScript and Vite build passed with a large-chunk warning. |
| Extension | 232 tests passed. This suite does not demonstrate a signed-in browser workflow. |
| Isolated HTTP | Four telemetry routes rejected missing local headers, missing authentication, extension callers and foreign origins with 401/403 as appropriate. Two expected policy denials. No access control bypass. |
| Chrome | All five sections at 1440, 768 and 390 CSS pixels without document overflow. Keyboard actions, event details, snapshot and single-event downloads passed. No uncaught page errors in the center check. |
| Restart | Two pending runs had no worker. Both completed on attempt 1 with persisted worker identity after restart. |
| Performance | 40 calls per condition. HTTP median 82.797 to 81.124 ms, p95 91.439 to 99.135 ms. See the [measurement design](PERFORMANCE-PROFILING.md). |

## Execution evidence and limits

The final scripted runs were subagent-69ab88d2-d2af-5d2c-9d4d-60c753b24b7e and subagent-85bcd06b-7b97-5c96-a0c0-cb8325468dee under boot-fa2e8605-c61e-4113-a423-0173566ad11a. For the filtered child, assertions covered parent creation, reservation, browser queue, early answer awaiting sync, synthetic tab 23, claim, MCP sync, finalizer, completion and a later same-turn parent wait. Other stages had no tab ID. Persisted timestamps were nondecreasing. The scripted early callback did not establish a real browser model response.

The read-only center leaves authenticated MCP reachability and browser tab authorization unknown. The isolated harness separately exercised authenticated MCP. Actual signed-in extension execution, model identity, sustained production overhead and separate queue timing remain unverified. Some new UI strings fall back to English. Existing Phase 2.2 runtime findings include three Windows privilege 1314 symlink failures and two Git behavior failures. This phase did not rerun the entire workspace or establish that those issues were resolved.
