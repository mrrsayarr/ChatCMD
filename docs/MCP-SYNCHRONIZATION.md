# MCP user-message synchronization

Every ChatCMD tool operation belongs to the user message synchronized for its task and turn. `agent_user_message` records that message and returns `taskId` and `turnId`. Follow-up tools must carry both identifiers from that response. The HTTP MCP session identifies an authenticated transport connection; it does not identify the active task or turn.

```mermaid
sequenceDiagram
    participant C as MCP client
    participant H as HTTP transport
    participant I as Runtime identity resolver
    participant D as Timeline store
    C->>H: agent_user_message(content)
    H->>I: authenticated agent + transport session + request metadata
    I->>D: resolve/create task and turn; persist user message
    D-->>C: taskId, turnId, nextCallContext
    C->>H: tool(taskId, turnId, arguments)
    H->>I: authenticated agent + same task/turn
    I->>D: verify exact synchronized user event
    alt exact task/turn event exists
        I-->>C: authorized tool result
    else missing, mismatched, or unknown turn
        I-->>C: user_message_sync_required or conversation_identity_unbound
    end
```

## Client usage

Use the returned `nextCallContext` to carry the identifiers without reconstructing them. For example, an OpenCode Code Mode call can spread the object into each follow-up tool call:

```javascript
const sync = await agent_user_message({ content: currentUserMessage });
const files = await fs_list({ ...sync.nextCallContext, path: "." });
```

`nextCallContext` contains only `taskId` and `turnId`. The existing top-level `taskId` and `turnId` fields remain available to clients that already read them directly. Reuse the same pair for all tools in that turn, including after an MCP reconnect. A new user message starts a new turn and must be synchronized before its tools run.

If a client omits the pair, ChatCMD does not infer a turn from the transport session or choose a recent bridge task. If a task and turn cannot be resolved, the tool fails with `user_message_sync_required`. An unbound OpenAI conversation scope retains the more specific `conversation_identity_unbound` response. A task that is stopped or disallowed retains its existing lifecycle or approval error.

## Identity and authorization boundaries

The HTTP transport authenticates the agent and derives a credential-free local MCP session from the remote MCP session. The optional OpenAI session metadata is fingerprinted separately. Neither value is accepted as a task or turn identifier. Runtime identity resolution can use an explicit pair, a durable turn binding, or an already bound conversation scope; it validates the authenticated agent and local device before use.

Before a non-message tool writes task or session state, the runtime verifies a user timeline event for the exact resolved `(taskId, turnId)`. Browser transcript observations do not count as MCP synchronization. A missing or different turn is rejected before the task is reopened or a browser route is claimed. Existing task and turn bindings allow a correctly identified continuation after reconnection.

The MCP transport authentication, tool allowlist, task ownership, filesystem authorization, and execution approval checks remain in force. Synchronization is an additional requirement and does not grant tool permission.
