# Phase 2.3.2 — ChatGPT connected-app verification

2026-12-13 · main · e604ac8 · uncommitted · **PARTIAL**

## Live evidence

In the signed-in Chrome profile, ChatGPT's managed plugins list displayed “Henüz hiç eklenti yüklemedin” with an empty search field. The catalog had no ChatCMD result. Searching for OpenCode returned unrelated products including MECE → OpenCode. No app was installed and no permissions changed.

The earlier run `subagent-b47dd85f-ce44-5a75-a454-4f83f9e24bd4` used the OpenCode MCP profile. Local SQLite showed three browser tab reports, no worker start and no child tool receipts. Its parent recorded one start, 17 waits and its own finalizer. The stored failure was “Browser child returned a response before MCP user-message synchronization.” The stored local profile includes agent_user_message, fs_read_text and agent_turn_complete. This is evidence of local authorization only.

## Configuration boundary

The previous browser route inserted an @name as text. The first selection patch compared a picker row with a chip whose expected ID came from that same row. Neither establishes that the app is provisioned for this profile. The updated implementation requires an independent ID binding.

1. In the intended ChatGPT workspace, verify that an authorized custom MCP app is installed and exposes the intended ChatCMD server's tools. Check its publisher, endpoint ownership and tool inventory through the normal management workflow. Keep credentials out of configuration examples, logs and chat. Do not use an unrelated catalog app or a public tunnel for this check.
2. Use the exact local MCP profile name as the app display name. Obtain the app's non-secret identity independently from the verified registration. If the identity or tool mapping cannot be established, leave the binding unset.
3. The runtime reads `CHATCMD_MCP_APP_IDS` as a JSON object mapping exact profile names to non-secret application IDs. For example, `{"ExampleProfile":"connector_example_only"}` is illustrative and does not represent a real app. Use the identifier portion of the app mention path, without the URI scheme. Do not enter a server URL, credential or session identifier. No default binding ships with ChatCMD.
4. Use matching Rust, Web and extension sources together. The extension manifest is 0.1.21 and the connected-app protocol is 2. No installed client was upgraded by this verification.

The pin is an operator assertion of identity. It cannot attest the remote server's current tool inventory. The picker requires a unique matching name, the configured ID, the corresponding non-editable chip and a current request before clicking Send. It checks the attempt marker in the submitted user message. Diagnostics displays app selection separately from agent_user_message, worker claim and finalization.

## Acceptance still required

Create a disposable fixture through an authorized ChatCMD operation. Put only its path and the read instructions in the child prompt. Compare the exact returned bytes locally without printing the value. Require a successful fs_read_text receipt for that child and turn, a persisted child agent_turn_complete and a matching parent result. Repeat for a second independent child. Check duplicate delivery, temporary disconnect and recovery, and persistence after a disposable restart. An ordinary response, a chip or a local tool list alone cannot pass this check.

## Source and test map

| Area | Files and functions |
| --- | --- |
| Profile binding | `src/runtime_host/subagent_fallback.rs` connected_app_id and app_id_from, `src/runtime_host/subagents/dispatch_facts.rs`, `src/api/subagent_fallback_events.rs` fallback_request_value |
| Admission | `web/src/api.ts`, `web/src/tasks/GlobalSubagentFallbackBridge.tsx`, `web/src/chatgptBridge.ts` dispatchSubagentFallback, `web/src/extensions/copy.ts` |
| Browser transport | `chatgpt-extension/manifest.json`, `background.js`, `background-tabs.js`, `background-io.js` sendToChatGpt and handleProgress |
| Composer | `content-chatgpt.js` runRequest, `content-chatgpt-compose.js` submitPrompt, `content-chatgpt-app.js` candidate, verified and submit |
| Evidence | `src/api/subagent_fallback.rs`, `src/api/diagnostics_timeline.rs`, `web/src/pages/DiagnosticsTimeline.tsx`, `web/src/pages/DiagnosticEvidence.tsx` |
| Tests | Extension connected-app, background-io and content-chatgpt suites, Web bridgeAck, chatgptBridgeTimeout, subagentBridge and diagnosticsCenter suites, Rust subagent_fallback_tests, subagent_picker_failure_tests and subagent_browser_completion_tests |

Local logs are under `target/phase232-*`. The test Web bundle is isolated in `target/phase232-web-dist`. The picker suite uses simulated DOM fixtures. The signed-in directory inspection was read-only. The new extension has not been validated against a real installed ChatCMD app.
