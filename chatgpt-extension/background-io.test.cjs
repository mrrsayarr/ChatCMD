const assert = require('node:assert/strict');
const test = require('node:test');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const vm = require('node:vm');

test('a completed request restores its observation context from the bound tab', async () => {
  const requestId = '11111111-1111-4111-8111-111111111111';
  const conversationId = 'conversation-a';
  const url = `https://chatgpt.com/c/${conversationId}`;
  const stored = {};
  const posts = [];
  const context = vm.createContext({
    REQUEST_PREFIX: 'request:', CONVERSATION_PREFIX: 'conversation:',
    chrome: { tabs: { get: async () => ({ id: 7, url }) }, storage: { session: {
      get: async (key) => key === null ? stored : { [key]: stored[key] },
      set: async (values) => Object.assign(stored, values), remove: async (key) => { delete stored[key]; },
    } } },
    AbortSignal, URL,
    fetch: async (endpoint, options) => {
      if (options.method === 'GET') return { ok: true, json: async () => ({ id: requestId, conversationId, conversationUrl: url }) };
      posts.push({ path: new URL(endpoint).pathname, body: JSON.parse(options.body) });
      return { ok: true, status: 200, json: async () => ({ accepted: true }) };
    },
  });
  vm.runInContext(readFileSync(join(__dirname, 'background-io.js'), 'utf8'), context);
  stored[`conversation:${conversationId}`] = { tabId: 7, requestId, localBaseUrl: 'http://127.0.0.1:8080' };
  const response = await context.handleProgress({ stage: 'observation', requestId, conversationId,
    conversationUrl: url, userMessageId: 'user-a', revision: 1, messages: [{ id: 'answer-a', content: 'Visible answer' }] }, 7);
  assert.equal(response.accepted, true);
  assert.equal(posts[0].path, `/api/local/chatgpt/bridge/${requestId}/observation`);
  assert.equal(stored[`request:${requestId}`].tabId, 7);
});

test('duplicate run admission is logged with scoped IDs and no prompt text', async () => {
  const logs = [];
  const sent = [];
  const context = vm.createContext({
    REQUEST_PREFIX: 'request:', CONVERSATION_PREFIX: 'conversation:', LOG_KEY: 'logs', MAX_LOGS: 200,
    setTimeout, clearTimeout, AbortSignal, URL,
    chrome: {
      tabs: { sendMessage: async (tabId, payload) => {
        sent.push({ tabId, payload });
        if (payload.type === 'chatcmd-content-alive') return { ok: true, captureProtocol: 2, renderProtocol: 1, captureReady: true };
        return { ok: true, duplicate: true };
      } },
      storage: { local: {
        get: async (key) => ({ [key]: logs }),
        set: async (values) => { logs.splice(0, logs.length, ...values.logs); },
      } },
    },
    fetch: async () => { throw new Error('offline'); },
  });
  vm.runInContext(readFileSync(join(__dirname, 'background-io.js'), 'utf8'), context);
  const response = await context.sendToChatGpt(42, {
    type: 'chatcmd-chatgpt-run', requestId: 'subagent:child-1:2', submittedContent: 'SECRET PROMPT',
  });
  assert.equal(response.duplicate, true);
  assert.equal(sent.find((item) => item.payload.type === 'chatcmd-chatgpt-run').payload.tabId, 42);
  const logText = logs.map((entry) => entry.message).join('\n');
  assert.ok(logText.includes('tabId=42') && logText.includes('requestId=subagent:child-1:2')
    && logText.includes('subagentId=child-1') && logText.includes('attempt=2'));
  assert.ok(!logText.includes('SECRET PROMPT'));
});

test('connected app runs require the new receiver capability before sending the prompt', async () => {
  const sent = [];
  const context = vm.createContext({
    REQUEST_PREFIX: 'request:', CONVERSATION_PREFIX: 'conversation:', LOG_KEY: 'logs', MAX_LOGS: 20,
    chrome: { tabs: { sendMessage: async (_tabId, payload) => {
      sent.push(payload);
      return { ok: true, captureProtocol: 2, renderProtocol: 1, captureReady: true };
    } } },
    logExtension: async () => {},
  });
  vm.runInContext(readFileSync(join(__dirname, 'background-io.js'), 'utf8'), context);
  await assert.rejects(context.sendToChatGpt(5, {
    type: 'chatcmd-chatgpt-run', requestId: 'subagent:child:1', submittedContent: 'SECRET',
    connectedApp: 'Drive', requireConnectedApp: true,
  }), { message: 'CHATCMD_APP_BRIDGE_OUTDATED' });
  assert.deepEqual(sent.map((payload) => payload.type), ['chatcmd-content-alive']);
});

test('connected app selection errors preserve exact codes and submit only once', async () => {
  const codes = ['CHATCMD_APP_NOT_FOUND', 'CHATCMD_APP_AMBIGUOUS', 'CHATCMD_APP_PICKER_UNAVAILABLE',
    'CHATCMD_APP_UNCONFIRMED', 'CHATCMD_APP_NOT_CONFIGURED', 'CHATCMD_APP_BRIDGE_OUTDATED'];
  for (const code of codes) {
    const sent = [];
    const context = vm.createContext({
      LOG_KEY: 'logs', MAX_LOGS: 20,
      chrome: { tabs: { sendMessage: async (_tabId, payload) => {
        sent.push(payload);
        if (payload.type === 'chatcmd-content-alive') return {
          ok: true, captureProtocol: 2, renderProtocol: 1, captureReady: true, connectedAppRoutingProtocol: 2,
        };
        return { ok: false, error: code };
      } }, storage: { local: { get: async (key) => ({ [key]: [] }), set: async () => {} } } },
      logExtension: async () => {},
    });
    vm.runInContext(readFileSync(join(__dirname, 'background-io.js'), 'utf8'), context);
    await assert.rejects(context.sendToChatGpt(5, {
      type: 'chatcmd-chatgpt-run', requestId: 'subagent:child:1', submittedContent: 'SECRET',
      connectedApp: 'Drive', requireConnectedApp: true,
    }), { message: code });
    assert.equal(sent.filter((payload) => payload.type === 'chatcmd-chatgpt-run').length, 1, code);
  }
});

test('subagent started callback reports app selection after confirmed submit', async () => {
  const requestId = 'subagent:child:1';
  const posts = [];
  const stored = { [`request:${requestId}`]: { mode: 'subagent', localBaseUrl: 'http://localhost:8080',
    subagentId: 'child', attempt: 1, connectedApp: 'Drive', connectedAppId: 'connector_fixture', tabId: 5 } };
  const context = vm.createContext({ REQUEST_PREFIX: 'request:', CONVERSATION_PREFIX: 'conversation:',
    preferredConversationIdentity: async () => ({}),
    chrome: { storage: { session: {
      get: async (key) => key === null ? stored : { [key]: stored[key] },
      set: async (values) => Object.assign(stored, values),
    } }, tabs: { get: async () => ({ id: 5, url: 'https://chatgpt.com/' }) } },
    AbortSignal, URL,
    fetch: async (endpoint, options) => {
      posts.push({ path: new URL(endpoint).pathname, body: JSON.parse(options.body) });
      return { ok: true, status: 200, json: async () => ({ accepted: true }) };
    },
  });
  vm.runInContext(readFileSync(join(__dirname, 'background-io.js'), 'utf8'), context);
  await context.handleProgress({ requestId, stage: 'started', connectedApp: 'Drive',
    selectedConnectedApp: 'Drive', selectedAppId: 'connector_fixture', submitted: true }, 5);
  assert.equal(posts[0].path, '/api/local/subagents/child/fallback/started');
  assert.equal(posts[0].body.connectedApp, 'Drive');
  assert.equal(posts[0].body.selectedConnectedApp, 'Drive');
  assert.equal(posts[0].body.selectedAppId, 'connector_fixture');
  assert.equal(posts[0].body.submitted, true);
});
