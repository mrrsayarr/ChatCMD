// Deterministic local worker used only by Phase 2.7.1 development tests.
// It is NOT an AI provider: it claims a reserved ChatCMD child, performs one
// authorized read, waits, and finalizes through the real MCP lifecycle.
'use strict';
const fs = require('node:fs');
const path = require('node:path');

const endpoint = process.env.CHATCMD_LOCAL_MCP_ENDPOINT;
const childTaskId = process.env.CHATCMD_LOCAL_CHILD_TASK_ID;
const childTurnId = process.env.CHATCMD_LOCAL_CHILD_TURN_ID;
const subagentId = process.env.CHATCMD_LOCAL_SUBAGENT_ID;
const workspace = process.env.CHATCMD_LOCAL_WORKSPACE;
const delayMs = Number(process.env.CHATCMD_LOCAL_WORKER_DELAY_MS || 1200);
const logPath = path.join(workspace, `mock-worker-${subagentId}.log`);
const scope = `child-${subagentId}`;

function log(event, extra = {}) {
  fs.appendFileSync(logPath, JSON.stringify({ event, at: Date.now(), pid: process.pid, ...extra }) + '\n');
}

let sessionId = null;
let nextId = 1;

function parseBody(text, contentType) {
  if (!text.trim()) return null;
  if (contentType.includes('text/event-stream')) {
    const messages = [];
    for (const line of text.split(/\r?\n/)) {
      if (!line.startsWith('data:')) continue;
      const data = line.slice(5).trim();
      if (!data || data === '[DONE]') continue;
      try { messages.push(JSON.parse(data)); } catch { /* partial frame */ }
    }
    return messages.at(-1) ?? null;
  }
  return JSON.parse(text);
}

async function rpc(method, params, notification = false) {
  if (!endpoint) throw new Error('missing CHATCMD_LOCAL_MCP_ENDPOINT');
  const id = notification ? undefined : nextId++;
  const payload = { jsonrpc: '2.0', method, ...(id === undefined ? {} : { id }), ...(params === undefined ? {} : { params }) };
  const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
  if (sessionId) { headers['mcp-session-id'] = sessionId; headers['mcp-protocol-version'] = '2025-03-26'; }
  const response = await fetch(endpoint, { method: 'POST', headers, body: JSON.stringify(payload) });
  const session = response.headers.get('mcp-session-id');
  if (session) sessionId = session;
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} HTTP ${response.status}`);
  if (notification) return null;
  const message = parseBody(text, response.headers.get('content-type') || '');
  if (!message) throw new Error(`${method} returned no message`);
  if (message.error) throw new Error(`${method} JSON-RPC error: ${JSON.stringify(message.error)}`);
  return message.result;
}

function unwrap(result) {
  const text = (result?.content ?? []).find((item) => item.type === 'text')?.text ?? '';
  try { return JSON.parse(text); } catch { return text; }
}

async function callTool(name, args) {
  return unwrap(await rpc('tools/call', { name, arguments: args, _meta: { 'openai/session': scope } }));
}

(async () => {
  log('started', { childTaskId, childTurnId });
  await rpc('initialize', { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: 'chatcmd-mock-local-worker', version: '1' } });
  await rpc('notifications/initialized', undefined, true);

  const sync = await callTool('agent_user_message', {
    content: `CMDGPT_SUBAGENT_ID=${subagentId}`,
    taskId: childTaskId,
    turnId: childTurnId,
  });
  if (!sync?.userMessageSynced) throw new Error(`claim not synchronized: ${JSON.stringify(sync).slice(0, 300)}`);
  const ctx = sync.nextCallContext ?? { taskId: sync.taskId, turnId: sync.turnId };
  log('claimed', { taskId: ctx.taskId, turnId: ctx.turnId });

  const read = await callTool('fs_read_text', {
    ...ctx,
    path: path.join(workspace, 'shared-fixture.txt'),
  });
  if (typeof read?.content !== 'string') throw new Error(`read failed: ${JSON.stringify(read).slice(0, 300)}`);
  log('read', { chars: read.content.length });

  await new Promise((resolve) => setTimeout(resolve, Math.max(0, delayMs)));
  log('overlap-window-end');

  const final = await callTool('agent_turn_complete', {
    ...ctx,
    content: `Mock local worker ${subagentId} completed its read-only verification.`,
  });
  if (!final?.accepted) throw new Error(`finalizer rejected: ${JSON.stringify(final).slice(0, 300)}`);
  log('finalized', { status: final.status });
  process.exit(0);
})().catch((error) => {
  try { log('failed', { error: String(error.message ?? error).slice(0, 500) }); } catch { /* ignore */ }
  console.error(String(error.message ?? error));
  process.exit(1);
});
