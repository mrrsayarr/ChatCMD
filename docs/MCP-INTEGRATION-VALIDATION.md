# MCP integration validation

2026-12-12 · Windows · OpenCode 2.5.1 · Node 26.13.1 · ChatCMD 0.1.0

## Reproduce from the repository root

```powershell
rtk npm --prefix web run build
rtk cargo build --bin chat-cmd-client --target-dir target/phase22-build --config profile.dev.debug=0
rtk npm install --prefix target/phase22-browser --no-save --ignore-scripts playwright-core
rtk proxy node scripts/phase22-live.cjs target/phase22-build/debug/chat-cmd-client.exe --opencode --browser
```

Omit the optional switches to test only the HTTP clients. The browser check uses installed Chrome in a disposable profile. The OpenCode check requires the CLI on PATH. The helper creates a fresh directory under target/phase22-*, a loopback server, random GUI credentials and an isolated workspace. It uses the normal authenticated setup, conversation decision and single-operation approval endpoints. Only fixture reads and npm version checks receive per-request decisions. The provisioned agent has tool-fs-read and tool-command_run. The test never changes the existing server's configuration. Keep generated databases, profiles and logs out of source control.

## Client matrix

| Route | Observed | Boundary |
|---|---|---|
| Streamable HTTP | initialize 2025-03-26, initialized notification, tools/list, tools/call and session headers succeeded | No sampling capability requested |
| External OpenCode | CLI connected to 63 tools. The local test provider received 12 top-level functions including execute. No top-level agent_* names. | Scripted provider, no hosted inference |
| OpenCode Code Mode | Three successful tool receipts in task-e1df432f-304a-50f6-9b0a-41bfbf5815d5 on one turn | No OpenCode-driven browser child |
| Independent Node clients | Two real claims, denied fs_stat, approved fs_read_text, exact reports, duplicate finalizers, parent wait, command and finalizer | Scripted workers, no model identity |
| Chrome | HTTP 200 at /diagnostics, loading while telemetry responses were gated, real JSON download and event ID checked | Management UI only |
| Restart | Graceful shutdown, fresh server against same database, two worker IDs/statuses and three authoritative event IDs and payloads rechecked | No active Chrome tab restored |

OpenCode advertised the server as “63 tools, none shown” within Code Mode. Look for the server namespace in the session catalog. In this fixture it was `tools["phase22"]`. Do not assume that a missing top-level function means failed negotiation. Inspect the actual tool list and authorization separately. The MCP lifecycle tools are handled explicitly by `src/runtime_host/dispatch/tool_authorization.rs`. A catalog entry alone does not authorize filesystem or terminal work.

In the isolated probe, omitting explicit context on a later call left a second pending conversation. Reusing the taskId and turnId from agent_user_message yielded successful agent_subagent_wait and agent_turn_complete receipts on the original turn. See `scripts/phase22-opencode.cjs` for the local provider and `scripts/phase22-live.cjs` for independent SQLite verification. The CLI used a process-local remote MCP configuration and isolated user directories. No permanent connector was installed.

The MCP crate tests include session invalidation on restart, catalog mismatch recovery and schema contracts. For a restarted server initialize a fresh session and list the tools again. This run does not establish compatibility for other client versions, a persistent user configuration or a real hosted model.
