// Phase 2.7.1 local-worker acceptance harness. Isolated server, disposable DB
// and workspace. The mock worker is not an AI provider.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { once } = require('node:events');
const { spawn } = require('node:child_process');
const { DatabaseSync } = require('node:sqlite');
const { setTimeout: delay } = require('node:timers/promises');

const binary = path.resolve(process.argv[2] || 'target/debug/chat-cmd-client.exe');
const realMode = process.argv.includes('--real-open');
const root = fs.mkdtempSync(path.resolve('target/phase271-local-'));
const workspace = path.join(root, 'workspace');
const database = path.join(root, 'test.db');
fs.mkdirSync(workspace);
fs.writeFileSync(path.join(workspace, 'shared-fixture.txt'), 'phase 2.7.1 shared fixture\n');
const workerFixtures = [1, 2].map((index) => {
  const value = crypto.randomUUID();
  const file = path.join(workspace, `worker-fixture-${index}.txt`);
  fs.writeFileSync(file, `phase 2.7.2 worker fixture ${value}\n`);
  return { file, value };
});
const password = `local-${crypto.randomUUID()}`;
let processHandle;
let origin;
let cookie;
let port;

function freePort() {
  return new Promise((resolve, reject) => {
    const server = require('node:net').createServer();
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const port = server.address().port;
      server.close(() => resolve(port));
    });
  });
}

async function boot(extraEnv = {}) {
  port ??= await freePort();
  origin = `http://127.0.0.1:${port}`;
  cookie = undefined;
  processHandle = spawn(binary, [], {
    cwd: workspace,
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      CHATCMD_BIND: '127.0.0.1',
      CHATCMD_PORT: String(port),
      CHATCMD_DB_PATH: database,
      CHATCMD_LOG_PATH: path.join(root, 'server.log'),
      CHATCMD_WEB_DIST: path.resolve(process.env.CHATCMD_TEST_WEB_DIST || 'target/phase25-web-dist'),
      ...extraEnv,
    },
  });
  for (let index = 0; index < 150; index++) {
    if (processHandle.exitCode !== null) throw new Error('ChatCMD server exited during startup');
    const ping = await fetch(`${origin}/api/ping`).catch(() => null);
    if (ping?.ok) return;
    await delay(100);
  }
  throw new Error('ChatCMD startup timeout');
}

async function local(route, body, method) {
  const response = await fetch(`${origin}/api/local/${route}`, {
    method: method || (body ? 'POST' : 'GET'),
    redirect: 'error',
    headers: {
      'x-chatcmdclient': 'local-ui',
      'content-type': 'application/json',
      cookie: cookie || '',
    },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(10_000),
  });
  if (!response.ok) throw new Error(`local HTTP ${response.status} for ${route}: ${(await response.text()).slice(0, 300)}`);
  cookie = response.headers.get('set-cookie')?.split(';')[0] || cookie;
  const text = await response.text();
  return text ? JSON.parse(text) : null;
}

async function stopServer() {
  if (!processHandle || processHandle.exitCode !== null) return;
  await local('system/exit', {}).catch(() => undefined);
  await Promise.race([once(processHandle, 'exit'), delay(5_000)]);
  if (processHandle.exitCode === null) processHandle.kill();
}

let mcpSession = null;
let mcpId = 1;

function parseMcpBody(text, contentType) {
  if (!text.trim()) return null;
  if (contentType.includes('text/event-stream')) {
    const messages = [];
    for (const line of text.split(/\r?\n/)) {
      if (!line.startsWith('data:')) continue;
      const data = line.slice(5).trim();
      if (!data || data === '[DONE]') continue;
      try { messages.push(JSON.parse(data)); } catch { /* partial */ }
    }
    return messages.at(-1) ?? null;
  }
  return JSON.parse(text);
}

async function mcpRpc(endpoint, method, params, notification = false) {
  const id = notification ? undefined : mcpId++;
  const payload = { jsonrpc: '2.0', method, ...(id === undefined ? {} : { id }), ...(params === undefined ? {} : { params }) };
  const headers = { 'content-type': 'application/json', accept: 'application/json, text/event-stream' };
  if (mcpSession) { headers['mcp-session-id'] = mcpSession; headers['mcp-protocol-version'] = '2025-03-26'; }
  const response = await fetch(endpoint, { method: 'POST', headers, body: JSON.stringify(payload) });
  const session = response.headers.get('mcp-session-id');
  if (session) mcpSession = session;
  const text = await response.text();
  if (!response.ok) throw new Error(`${method} HTTP ${response.status}`);
  if (notification) return null;
  const message = parseMcpBody(text, response.headers.get('content-type') || '');
  if (!message) throw new Error(`${method} returned no message`);
  if (message.error) throw new Error(`${method} JSON-RPC error: ${JSON.stringify(message.error)}`);
  return message.result;
}

function unwrap(result) {
  const text = (result?.content ?? []).find((item) => item.type === 'text')?.text ?? '';
  try { return JSON.parse(text); } catch { return text; }
}

(async () => {
  await boot();
  await local('auth/setup', { password, confirmPassword: password });
  const profile = await local('mcp/agents', {
    name: 'Phase 2.7.1 local worker agent',
    enabled: true,
    toolIds: ['tool-fs-read', 'tool-fs_list', 'tool-command_run'],
  });
  const endpoint = profile.endpoint;
  assert(endpoint.startsWith(origin));
  const settings = await local('settings');
  settings.approveNewConversations = false;
  settings.executionMode = 'allowAll';
  settings.subagentConcurrency = 5;
  await local('settings', settings, 'PUT');
  await stopServer();

  await boot({
    CHATCMD_LOCAL_WORKER_ENABLED: 'true',
    CHATCMD_LOCAL_WORKER_MCP_ENDPOINT: endpoint,
    ...(realMode
      ? {
          CHATCMD_LOCAL_WORKER_PROVIDER: 'opencode',
          CHATCMD_LOCAL_WORKER_MODEL: 'opencode/subq-savant-1.4-free',
          CHATCMD_LOCAL_WORKER_LIVE_MODEL: 'true',
        }
      : {
          CHATCMD_LOCAL_WORKER_PROVIDER: 'mock',
          CHATCMD_LOCAL_WORKER_MODEL: 'mock/deterministic',
          CHATCMD_LOCAL_WORKER_MOCK_SCRIPT: path.resolve('scripts/mock-local-worker.cjs'),
          CHATCMD_LOCAL_WORKER_DELAY_MS: '1500',
        }),
  });
  await local('auth/login', { password });

  await mcpRpc(endpoint, 'initialize', { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: 'phase271-parent', version: '1' } });
  await mcpRpc(endpoint, 'notifications/initialized', undefined, true);
  const parentMeta = { 'openai/session': 'phase271-parent' };
  const parent = unwrap(await mcpRpc(endpoint, 'tools/call', {
    name: 'agent_user_message',
    arguments: { content: 'Phase 2.7.1 local worker harness' },
    _meta: parentMeta,
  }));
  const parentContext = parent.nextCallContext ?? { taskId: parent.taskId, turnId: parent.turnId };

  const protocolRequest = (fixture) => `Act as a ChatCMD local worker and follow this protocol exactly. 1) Your first tool call MUST be the ChatCMD MCP tool agent_user_message with content exactly the CMDGPT_SUBAGENT_ID marker line at the end of this message. 2) Read nextCallContext from its result. 3) Call the ChatCMD MCP tool fs_read_text with that taskId and turnId and path ${fixture}. 4) Call the ChatCMD MCP tool agent_turn_complete with the same taskId and turnId and content equal to the exact file content you read. Do not use native shell, read, write or edit tools. Do not modify any file.`;
  const childRequests = realMode
    ? [
        ['Real worker A', protocolRequest(workerFixtures[0].file)],
        ['Real worker B', protocolRequest(workerFixtures[1].file)],
      ]
    : [
        ['Worker A', 'Read the shared fixture and report its first line.'],
        ['Worker B', 'Read the shared fixture and report its size.'],
      ];
  const starts = [];
  for (const [name, request] of childRequests) {
    starts.push(unwrap(await mcpRpc(endpoint, 'tools/call', {
      name: 'agent_subagent_start',
      arguments: { ...parentContext, name, request },
      _meta: parentMeta,
    })));
  }
  const duplicateStart = realMode ? null : unwrap(await mcpRpc(endpoint, 'tools/call', {
    name: 'agent_subagent_start',
    arguments: { ...parentContext, name: 'Worker A', request: 'Read the shared fixture and report its first line.' },
    _meta: parentMeta,
  }));

  let wait;
  for (let attempt = 0; attempt < (realMode ? 24 : 8); attempt++) {
    wait = unwrap(await mcpRpc(endpoint, 'tools/call', {
      name: 'agent_subagent_wait',
      arguments: { ...parentContext, timeoutMs: 5000 },
      _meta: parentMeta,
    }));
    if (wait.allFinished) break;
  }
  const parentFinal = unwrap(await mcpRpc(endpoint, 'tools/call', {
    name: 'agent_turn_complete',
    arguments: { ...parentContext, content: 'Phase 2.7.1 local worker harness complete.' },
    _meta: parentMeta,
  }));
  await stopServer();

  const db = new DatabaseSync(database, { readOnly: true });
  const subagentIds = starts.map((start) => start.subagentId);
  const runs = subagentIds.map((id) => db.prepare('SELECT id,child_task_id,status,worker_id,attempt,started_at_ms,completed_at_ms,lease_expires_at_ms FROM subagent_runs WHERE id=?').get(id));
  const children = runs.map((run) => db.prepare('SELECT id,status FROM tasks WHERE id=?').get(run.child_task_id));

  if (realMode) {
    const evidence = runs.map((run, index) => {
      const childId = run.child_task_id;
      const events = db.prepare("SELECT kind,actor,COALESCE(json_extract(payload_json,'$.tool'),'') tool,COALESCE(json_extract(payload_json,'$.status'),'') status FROM timeline_events WHERE task_id=? ORDER BY created_at_ms,event_id").all(childId);
      const completion = db.prepare("SELECT payload_json FROM timeline_events WHERE task_id=? AND kind='status' AND json_extract(payload_json,'$.status')='completed' ORDER BY created_at_ms DESC,event_id DESC LIMIT 1").get(childId);
      const finalContent = completion ? (JSON.parse(completion.payload_json).content ?? '') : '';
      return {
        subagentId: run.id,
        childTaskId: childId,
        processId: starts[index]?.processId ?? null,
        runStatus: run.status,
        workerId: run.worker_id,
        attempt: run.attempt,
        startedAtMs: run.started_at_ms,
        completedAtMs: run.completed_at_ms,
        leaseReleased: run.lease_expires_at_ms === null,
        fixtureValue: workerFixtures[index].value,
        finalContentIncludesFixture: finalContent.includes(workerFixtures[index].value),
        toolEvents: events.filter((event) => event.actor === 'tool' && event.tool).map((event) => `${event.kind}:${event.tool}:${event.status}`),
      };
    });
    const overlapMs = Math.max(0, Math.min(...evidence.map((item) => item.completedAtMs)) - Math.max(...evidence.map((item) => item.startedAtMs)));
    console.log(JSON.stringify({
      realMode: true,
      configuredModel: 'opencode/subq-savant-1.4-free',
      dispatchModes: starts.map((start) => start.dispatchMode),
      workerStarted: starts.map((start) => start.workerStarted),
      evidence,
      overlapMs,
      wait: { allFinished: wait.allFinished, allCompleted: wait.allCompleted, failedCount: wait.failedCount ?? null, partialCount: wait.partialCount ?? null, reportPendingCount: wait.reportPendingCount ?? null },
      parentFinal: { accepted: parentFinal.accepted, status: parentFinal.status },
    }, null, 2));
    assert.equal(starts.length, 2);
    assert(starts.every((start) => start.dispatchMode === 'localWorker' && start.workerStarted === true));
    assert.equal(new Set(starts.map((start) => start.processId)).size, 2, 'two distinct worker processes');
    assert(evidence.every((item) => item.runStatus === 'completed'));
    assert(evidence.every((item) => item.toolEvents.some((event) => event.includes('fs_read_text'))));
    assert(evidence.every((item) => item.finalContentIncludesFixture));
    assert(overlapMs > 0, 'model execution intervals must overlap');
    assert.equal(wait.allFinished, true);
    assert.equal(wait.allCompleted, true);
    assert.equal(parentFinal.accepted, true);
    return;
  }

  const logs = subagentIds.map((id) => fs.readFileSync(path.join(workspace, `mock-worker-${id}.log`), 'utf8').trim().split(/\r?\n/).map((line) => JSON.parse(line)));
  const timing = logs.map((entries) => ({
    pid: entries[0].pid,
    start: entries.find((entry) => entry.event === 'claimed')?.at,
    end: entries.find((entry) => entry.event === 'finalized')?.at,
  }));
  const overlap = Math.max(0, Math.min(...timing.map((item) => item.end)) - Math.max(...timing.map((item) => item.start)));

  console.log(JSON.stringify({
    dispatchModes: starts.map((start) => start.dispatchMode),
    workerStarted: starts.map((start) => start.workerStarted),
    subagentIds,
    childTaskIds: runs.map((run) => run.child_task_id),
    runStatuses: runs.map((run) => run.status),
    workerIds: runs.map((run) => run.worker_id),
    attempts: runs.map((run) => run.attempt),
    childStatuses: children.map((child) => child.status),
    workerPids: timing.map((item) => item.pid),
    duplicateStart: { dispatchMode: duplicateStart.dispatchMode, existing: duplicateStart.existing ?? false, workerStarted: duplicateStart.workerStarted ?? null },
    timing,
    overlapMs: overlap,
    wait: { allFinished: wait.allFinished, allCompleted: wait.allCompleted, failedCount: wait.failedCount ?? null, partialCount: wait.partialCount ?? null, reportPendingCount: wait.reportPendingCount ?? null },
    parentFinal: { accepted: parentFinal.accepted, status: parentFinal.status },
    duplicateRuns: db.prepare('SELECT COUNT(*) c FROM subagent_runs').get().c,
    duplicateChildren: db.prepare('SELECT COUNT(*) c FROM tasks WHERE id LIKE ?').get('task-subagent-%').c,
  }, null, 2));

  assert.equal(starts.length, 2);
  assert(starts.every((start) => start.dispatchMode === 'localWorker' && start.workerStarted === true));
  assert.equal(new Set(timing.map((item) => item.pid)).size, 2, 'two distinct OS processes');
  assert.equal(db.prepare('SELECT COUNT(*) c FROM subagent_runs').get().c, 2, 'duplicate dispatch created no run');
  assert(duplicateStart.dispatchMode === 'existing' || duplicateStart.existing === true, 'duplicate dispatch must be idempotent');
  assert(overlap > 0, 'worker execution windows must overlap');
  assert(runs.every((run) => run.status === 'completed' && run.worker_id));
  assert(children.every((child) => child.status === 'completed'));
  assert.equal(wait.allFinished, true);
  assert.equal(wait.allCompleted, true);
  assert.equal(parentFinal.accepted, true);
})().catch(async (error) => {
  console.error('FAILED', String(error && error.stack || error).slice(0, 1500));
  await stopServer().catch(() => undefined);
  process.exitCode = 1;
});


