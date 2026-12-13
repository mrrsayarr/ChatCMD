# ChatCMD Phase 2.3.3 — private MCP connection

2026-12-13 · main · e604ac8 · **PARTIAL**

## Current status — 2026-12-13

This section supersedes the earlier tunnel-creation status below; the earlier observations are retained as historical evidence. Terra created exactly one private tunnel, **ChatCMD Phase 2.3.3 Test**, in Personal Organization. No ChatGPT workspace is linked. The opaque suggested workspace ID does not establish a workspace association. No runtime credential or client profile is active; no risk notice was accepted, no connected app was created, and no app ID is available. No duplicate tunnel or unrestricted HTTP access was created.

The local adapter now supports explicit pre-connection discovery with `node scripts/phase233-child.cjs --discovery-only`. This mode has no endpoint, run, fixture or digest binding, makes no upstream request, advertises only the stable schemas for `agent_user_message`, `fs_read_text` and `agent_turn_complete`, and denies every `tools/call`. It rejects mixed discovery and bound configuration. In bound mode, the adapter still requires the per-run endpoint, child ID, dedicated fixture and digest; it enforces the preallocated task/turn, single-file fixture, expected digest, call order and finalizer. `scripts/phase233-check.cjs` compares discovery and bound catalogs exactly.

Verification: three focused discovery tests passed, including missing-binding discovery, denial of all three tool calls, invalid-binding fail-closed behavior and mixed-mode rejection. The isolated `scripts/phase22-live.cjs ... --phase233` run passed with two scripted children, including fixture reads, finalizers, SQLite persistence and restart checks. These are local scripted checks only; they do not verify a tunnel, connected app, workspace identity, live ChatGPT invocation, tunnel credential, or the live client profile. Upstream HTTP discovery still reports 63 tools, so the disposable server profile's one explicit `tool-fs-read` grant and the adapter's strict three-tool call gate remain essential. Do not connect the unrestricted catalog.

### Remaining steps for a real connection

1. Independently verify and link the intended ChatGPT workspace to the Personal Organization tunnel. Treat the suggested opaque workspace ID as unverified until confirmed through the actual workspace association.
2. Provision a minimum-scope runtime credential and isolated named stdio target through the approved local secret provider. Bind only a verified disposable child, never the normal ChatCMD profile. Do not put credentials in arguments, logs, source or diagnostics.
3. Configure the official tunnel client profile, verify it with `doctor --profile <name> --explain`, then check readiness and active polling. Keep its health port loopback-only and separate from ChatCMD's default port.
4. Only after verifying tunnel ownership and app identity, create/connect the private app in ChatGPT and verify the publisher and exact three-tool inventory. If the workspace requires OAuth, stop until an approved OAuth layer exists; the test adapter does not implement per-user OAuth.
5. Perform the genuine controlled ChatGPT flow and inspect sanitized evidence for app identity, actual tool invocation, worker claim, approved fixture read, child finalizer, exact parent result, SQLite persistence, restart and temporary disconnect. Do not report PASS from scripted tests alone.

## Observed boundary

No ChatCMD listener was running on the normal port at inspection. The existing Codex and OpenCode entries target IPv4 loopback HTTP on port 8080. The configured development server uses rmcp Streamable HTTP with JSON-RPC POST, SSE responses and a server-issued MCP session ID. A separate disposable server negotiated 2025-03-26 on an ephemeral loopback port. The integration check exercised real HTTP and SQLite. It used scripted clients.

The route template is `/mcp/{token}`. Treat the entire real URL as a secret. A database-backed path token selects the local agent. Query-string tokens are rejected. Origin checks and session ownership remain active. An invalid token returned 401 and a foreign Origin returned 403. No OAuth authorization server was established here. A local client URL cannot be entered as a public HTTPS server.

Sources in this checkout include `src/main.rs` (DatabaseAuth and ConfiguredOrigins), `crates/chatcmd-mcp/src/http_transport.rs`, `src/runtime_host/dispatch/tool_authorization.rs` and `src/runtime_host/subagents/registration.rs`. The base URLs managed in `src/api/tunnels.rs` are distinct from OpenAI Platform tunnel resources.

## Test profile and restrictions

The disposable profile ChatCMD Fixture has one explicit grant, tool-fs-read. Its HTTP discovery still returned 63 names. Lifecycle methods are handled specially by authorize_tool. Browser children must claim the same local agent as their parent. Do not connect the raw catalog or reuse either personal development agent.

`scripts/phase233-child.cjs` is a single-run local stdio test adapter. Its only operations are agent_user_message, fs_read_text and agent_turn_complete. The task, turn and marker must match a preallocated child. It requires a dedicated single-link fixture under the temporary test workspace and compares the read and final response with its expected digest. It rejects path overrides, extra arguments, shell calls, delegation, out-of-order calls and post-final replay. It returns only selected fields. It never forwards client-controlled MCP headers or arbitrary methods.

`scripts/phase233-check.cjs` launches the adapter for each local test run. Only the disposable harness supplies its endpoint, run, fixture and digest to the child process. The endpoint is never printed or written to a profile. `scripts/phase22-live.cjs --phase233` creates a new isolated database and fixture, exercises the test-only approvals and stops the server. It does not run the tunnel. Never point the approving test harness at an existing account or installation. The adapter is scoped to one run and its state lives in memory. It is not a durable multi-user tunnel service. A live deployment would need a separately authorized per-run provisioning and reconnection path. Do not expose the harness itself.

## Platform and ChatGPT steps

1. Sign in to [Platform tunnel settings](https://platform.openai.com/settings/organization/tunnels) for the intended organization. Verify the target ChatGPT workspace association. Tunnel creation requires Read and Manage. Running or selecting one requires Read and Use. Do not reuse a tunnel solely because its display name looks familiar.
2. Use [Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels) with outbound HTTPS only. Verify a dedicated tunnel and restrict its runtime credential to the required organization and tunnel access. Keep the runtime key in an approved local secret provider. Do not send it through chat, arguments, logs or source. Use an isolated named stdio target with only a verified child binding. Never point the tunnel at the normal ChatCMD profile. Keep the health port loopback-only and separate from ChatCMD's default 8080.
3. Check the [official client](https://github.com/openai/tunnel-client/releases/latest) with help quickstart and doctor --profile followed by the local profile name and --explain. Check readiness and active polling before discovery. No runtime key, target binding or verified tunnel ID was provisioned here. The local client returned “tunnel ID is required”. No daemon was started.
4. In [ChatGPT Plugins](https://chatgpt.com/plugins), choose Add → Add custom MCP server → Tunnel. Select the independently verified tunnel. The [supported flow](https://developers.openai.com/api/docs/guides/custom-mcp-server) offers OAuth, no authentication and mixed mode. Tunnel access and upstream authorization are separate. The test adapter has no per-user OAuth flow. If the workspace requires OAuth, stop until an approved OAuth layer is available. Do not convert ChatCMD credentials into a public URL or disable checks. Review the risk notice and any access grants with the owner before creating and installing the private plugin.
5. Verify publisher, tunnel ownership, exact three-tool inventory and successful controlled execution. Obtain the real app identifier independently from the verified registration before binding the exact local profile name in CHATCMD_MCP_APP_IDS. A tunnel ID, a Chrome chip and an MCP profile name cannot establish this identity. Follow [Phase 2.3.2](PHASE-2.3.2-MCP-VERIFICATION.md) for the picker and lifecycle requirements. Keep the actual fixture value out of the prompt. Check approval, read, child finalizer, exact parent return, restart and temporary disconnect in the live flow.

## Local reproduction

Requires Node 24+, installed Web dependencies, local Chrome and playwright-core under target/phase22-browser/node_modules. Run only from the repository root.

```powershell
cargo build --locked --bin chat-cmd-client --target-dir target/phase233-build --config profile.dev.debug=0
npm --prefix web run build -- --outDir ../target/phase232-web-dist
node scripts/phase22-live.cjs target/phase233-build/debug/chat-cmd-client.exe --phase233
```

| Check | Result |
| --- | --- |
| Rust application tests | 348 passed, one manual benchmark ignored |
| Extension | 254 passed |
| Focused Web | 42 passed in ten files |
| Scripted parent | task-chat-1159345d-0be9-5f64-b293-3572e86a7289 |
| Scripted children | subagent-a26cb3a2-ddbb-56e9-8700-5f177c2c0eef and subagent-40b3ae91-f4c2-5738-b782-9469faaf176f |
| Worker evidence | boot-42b2f87f-0bec-4b3a-95c4-f4ffc9dd975d, both completed on first claim |
| Diagnostics | Both contained reservation, dispatch, claim, synchronization, file read and finalizer. Neither had picker confirmation or browser tab assignment. |
| Parent and restart | Both reports matched the random fixture, parent finalized, and all three final records matched after isolated restart. |
| Browser recovery | scripts/phase233-recovery.cjs interrupted a disposable Chrome management WebSocket and observed reconnection, summary refresh and two distinct runs. No ChatGPT session or real extension was disconnected. |

The installed-plugin page showed an empty inventory. Platform initially redirected to sign-in. The session then resolved and the selected organization displayed “No tunnels yet” with Create tunnel enabled. The ChatGPT dialog listed four unverified tunnel choices. No identity or ownership relationship to ChatCMD was established for any of them. No connection was created or activated. Real ChatGPT tool invocation, model, worker, parent delivery and tunnel recovery remain unverified.

The verified Windows client archive was version 0.0.23, SHA-256 `9a6916c05318ec1eca4caeb2b1706e6f888560476633784aa93b887519bc5e36`. Only the client executable was extracted under `target/phase233-tools`. Local logs, disposable databases and build output are under `target/phase233-*`. Do not distribute those directories.
