// Node 24+. Run from repository root after cargo build and web build.
// Real MCP clients, scripted child workers. No browser or model is simulated as live.
const fs = require('node:fs');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const { setTimeout: delay } = require('node:timers/promises');
const { DatabaseSync } = require('node:sqlite');
const assert = require('node:assert/strict');
const restricted = process.argv.includes('--phase233');
const center = process.argv.includes('--diagnostics') ? require('./phase23-checks.cjs') : null;
const root = fs.mkdtempSync(path.resolve(restricted ? 'target/phase233-' : center ? 'target/phase23-' : 'target/phase22-'));
const workspace = path.join(root, 'workspace');
fs.mkdirSync(workspace);
const file = path.join(workspace, 'fixture.txt');
const sample = restricted ? require('node:crypto').randomBytes(32).toString('hex') : 'verified fixture';
fs.writeFileSync(file, sample);
const db = path.join(root, 'isolated.db');
const password = crypto.randomUUID() + 'aA1!';
let proc, cookie, origin, endpoint;
async function boot() {
  const server = require('node:net').createServer();
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  origin = 'http://127.0.0.1:' + port;
  proc = spawn(path.resolve(process.argv[2] || 'target/debug/chat-cmd-client' + (process.platform === 'win32' ? '.exe' : '')), [], {
    cwd: workspace, windowsHide: true, stdio: 'ignore',
    env: { ...process.env, CHATCMD_BIND: '127.0.0.1', CHATCMD_PORT: String(port),
      CHATCMD_DB_PATH: db, CHATCMD_LOG_PATH: path.join(root, 'server.log'), CHATCMD_WEB_DIST: path.resolve(process.env.CHATCMD_TEST_WEB_DIST || (restricted ? 'target/phase232-web-dist' : 'web/dist')) },
  });
  for (let i = 0; i < 120; i++) {
    if (proc.exitCode !== null) throw Error('startup failed');
    if (fs.existsSync(db) && (await fetch(origin + '/ping').catch(() => null))?.ok) return;
    await delay(100);
  }
  throw Error('startup timeout');
}
async function local(route, body, method = body ? 'POST' : 'GET') {
  const response = await fetch(origin + '/api/local/' + route, {method,
    headers: {'x-chatcmdclient':'local-ui', 'content-type':'application/json', cookie:cookie || ''},
    body: JSON.stringify(body), signal: AbortSignal.timeout(10000)});
  if (!response.ok) throw Error(route + ' HTTP ' + response.status);
  cookie = response.headers.get('set-cookie')?.split(';')[0] || cookie;
  return response.json();
}
async function client() {
  let session, id = 0;
  const scope = crypto.randomUUID();
  async function rpc(method, params, notification = false) {
    const res = await fetch(endpoint, {method:'POST', headers: {origin, accept:'application/json, text/event-stream',
      'content-type':'application/json', ...(session ? {'mcp-session-id':session, 'mcp-protocol-version':'2025-03-26'} : {})},
      body:JSON.stringify({jsonrpc:'2.0', id:notification ? undefined : ++id, method, params}),
      signal:AbortSignal.timeout(15000)});
    session = res.headers.get('mcp-session-id') || session;
    if (!res.ok) throw Error(method + ' HTTP ' + res.status);
    const text = await res.text();
    if (notification) return;
    const msg = JSON.parse(text.split(/\r?\n/).filter(x => x.startsWith('data:')).at(-1)?.slice(5) || text);
    if (msg.error) throw Error(method + ' rpc ' + msg.error.code);
    return msg.result;
  }
  const init = await rpc('initialize', {protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'phase22',version:'1'}});
  assert.ok(init.capabilities.tools);
  await rpc('notifications/initialized', {}, true);
  const tools = (await rpc('tools/list', {})).tools;
  console.log('catalog', init.protocolVersion,tools.length, tools.filter(t => t.name.startsWith('agent_')).map(t => t.name));
  return async (name, args) => {
    const start = performance.now();
    const result = await rpc('tools/call', {name, arguments:args, _meta:{'openai/session':scope}});
    const text = result.content?.[0]?.text || '';
    let value;
    try { value = JSON.parse(text); } catch { value = {text}; }
    console.log(name, Math.round(performance.now()-start), 'ms', result.isError ? 'ERROR' : 'ok');
    if (result.isError) throw Error(name + ' ' + (value.code || value.error?.code || text.match(/[a-z]+_[a-z_]+/)?.[0] || 'rejected'));
    return value;
  };
}
// Allow one exact, self-issued fixture operation through the normal GUI
// decision endpoint. Never grant "similar" calls or change global policy.
async function fixtureCall(call, tool, ctx) {
  const args = tool === 'fs_read_text' ? {path:file} : {executable:'npm',arguments:['--version'],cwd:workspace};
  const requestId = crypto.randomUUID();
  const work = call(tool, {...ctx,...args,requestId});
  const conn = new DatabaseSync(db,{readOnly:true});
  try {
    for (let i=0; i<100; i++) {
      const ready = await Promise.race([work.then(() => true), delay(100,false)]);
      if (ready) break;
      const row = conn.prepare("SELECT id FROM approvals WHERE state='pending' AND task_id=? AND json_extract(request_json,'$.turnId')=? AND json_extract(request_json,'$.tool')=? AND id=?").get(ctx.taskId,ctx.turnId,tool,requestId);
      if (!row) continue;
      await local('tasks/'+ctx.taskId+'/activities/'+row.id+'/approval',{decision:'allow',turnId:ctx.turnId});
      break;
    }
    return await work;
  } finally { conn.close(); }
}
async function run() {
  await boot();
  console.log('diagnostics', (await fetch(origin + '/diagnostics')).status);
  await local('auth/setup', {password, confirmPassword:password});
  await local('settings', {port:Number(new URL(origin).port), subagentConcurrency:3}, 'PUT');
  const toolIds = (await local('mcp/tools')).map(t => t.id).filter(id => (restricted ? ['tool-fs-read'] : ['tool-fs-read','tool-command_run']).includes(id));
  assert.equal(toolIds.length, restricted ? 1 : 2);
  endpoint = (await local('mcp/agents', {name:restricted ? 'ChatCMD Fixture' : 'Phase22', enabled:true, toolIds})).endpoint;
  assert.equal(new URL(endpoint).origin, origin);
  const approved = async (limit=60) => {
    for (let i=0; i<limit; i++) {
      const items = await local('tasks/approvals/pending');
      if (items.length === 1) return local('tasks/' + items[0].id + '/approve-execution', {});
      await delay(100);
    }
    throw Error('isolated conversation approval missing');
  };
  if (restricted) {
    const invalid = new URL('/mcp/invalid-test-only',origin);
    assert.equal((await fetch(invalid,{method:'POST'})).status,401);
    assert.equal((await fetch(endpoint,{method:'POST',headers:{origin:'https://invalid.example'}})).status,403);
    const profiles=await local('mcp/agents');
    assert.deepEqual(profiles.find(p=>p.name==='ChatCMD Fixture').toolIds, ['tool-fs-read']);
    console.log('PASS isolated read profile, invalid token 401, foreign origin 403');
    assert(!center && !process.argv.includes('--opencode'));
  }
  if (process.argv.includes('--opencode')) {
    await Promise.all([require('./phase22-opencode.cjs')(root,endpoint), approved(300)]);
    const conn = new DatabaseSync(db,{readOnly:true});
    const receipts = conn.prepare("SELECT task_id,turn_id,json_extract(payload_json,'$.tool') AS tool FROM timeline_events WHERE kind='tool_result' AND json_extract(payload_json,'$.status')='succeeded' ORDER BY created_at_ms").all();
    conn.close();
    assert.deepEqual(receipts.map(r=>r.tool),['agent_user_message','agent_subagent_wait','agent_turn_complete']);
    assert.equal(new Set(receipts.map(r=>r.task_id+'/'+r.turn_id)).size,1);
    console.log('PASS OpenCode receipts',receipts[0].task_id);
  }
  const parent = await client();
  const pending = parent('agent_user_message', {content:'Read the isolated fixture with two child agents in ' + workspace});
  const [{taskId, turnId}] = await Promise.all([pending, approved()]);
  console.log('parent', taskId);
  const ctx = {taskId, turnId};
  if (center && process.argv.includes('--bench')) await center.benchmark(parent,ctx,local);
  const start = name => parent('agent_subagent_start', {...ctx,name,request:'Read fixture.txt and report its value ' + name});
  const runs = await Promise.all([start('Reader A'),start('Reader B')]);
  assert.notEqual(runs[0].childTaskId, runs[1].childTaskId);
  for (const r of runs) {
    console.log('queued', r.subagentId, r.childTaskId, r.dispatchRoute, r.status, r.workerStarted, r.workerId);
    assert.equal(r.status, 'pending');
    assert.equal(r.workerStarted, false);
  }
  assert.equal((await start('Reader A')).childTaskId, runs[0].childTaskId);
  const queued = await local('subagents/fallback/pending');
  assert.equal(queued.length,2);
  assert.ok(queued.every(r=>r.unclaimedDispatch));
  if (!restricted) {
    // Send synthetic browser evidence twice through the real HTTP handler before
    // the first child synchronizes. Neither callback may consume the attempt.
    const route = 'subagents/'+runs[0].subagentId+'/fallback/';
    const evidence = {attempt:1,status:'completed',assistantContent:'Synthetic early answer',
      completionEvidence:{protocol:1,userMessageId:'u1',assistantMessageId:'a1',stableForMs:12000,generating:false}};
    for (let i=0;i<2;i++) {
      const reply = await local(route+'result',evidence);
      assert.equal(reply.reason,'awaiting_mcp_sync');
      assert.equal(reply.retryScheduled,false);
    }
    const heartbeat = await local(route+'heartbeat',{attempt:1});
    assert.equal(heartbeat.active,true);
    assert.equal(heartbeat.status,'pending');
    console.log('PASS synthetic early browser evidence over HTTP');
    if (center) {
      await local(route+'started',{attempt:1,tabId:23});
      await center.pending(origin,cookie,local);
    }
  }
  const reports = new Map();
  for (const r of runs) {
    if(restricted){
      await require('./phase233-check.cjs')({endpoint,run:r,file,db,local,value:sample});
      reports.set(r.subagentId,sample);
      const timeline=await local('telemetry/timeline?childTaskId='+encodeURIComponent(r.childTaskId));
      const stages=timeline.items[0].events.map(e=>e.stage);
      for(const stage of ['child_reserved','browser_queued','worker_claimed','mcp_synced','finalizer_received','child_completed'])assert(stages.includes(stage),stage);
      assert(timeline.items[0].events.some(e=>e.stage==='tool_success' && e.tool==='fs_read_text'));
      assert(!stages.includes('picker_confirmed') && !stages.includes('browser_tab_assigned'));
      console.log('PASS Diagnostics scripted stages',r.subagentId,stages.join(','));
      continue;
    }
    const child = await client();
    const c = {taskId:r.childTaskId, turnId:'turn-'+r.subagentId};
    const sync = await child('agent_user_message', {...c,content:'CMDGPT_SUBAGENT_ID='+r.subagentId});
    assert.equal(sync.taskId, c.taskId);
    assert.equal(sync.userMessageSynced, true);
    await assert.rejects(child('fs_stat',{...c,path:file}),/policy_denied/);
    console.log('PASS expected policy_denied');
    const read = await fixtureCall(child,'fs_read_text',c);
    assert.ok(JSON.stringify(read).includes('verified fixture'));
    const content = 'Read verified fixture for ' + r.subagentId;
    reports.set(r.subagentId,content);
    const done = await child('agent_turn_complete', {...c,content,workOutcome:'completed'});
    assert.equal(done.accepted,true);
    const dup = await child('agent_turn_complete', {...c,content:'duplicate ignored'});
    assert.equal(dup.duplicate,true);
  }
  const result = await parent('agent_subagent_wait',{...ctx,timeoutMs:2000});
  assert.equal(result.allFinished,true);
  assert.equal(result.subagents.length,2);
  for (const row of result.subagents) assert(row.report.content===reports.get(row.id));
  if (!restricted) {
    const cmd = await fixtureCall(parent,'command_run',ctx);
    assert.equal(cmd.exitCode,0);
  }
  assert.equal((await parent('agent_turn_complete',{...ctx,content:'Verified both reports.'})).accepted,true);
  const check = () => {
    const conn = new DatabaseSync(db,{readOnly:true});
    const rows = conn.prepare('SELECT id,worker_id,status,attempt FROM subagent_runs ORDER BY id').all();
    console.log('persisted', rows);
    console.log('Child timings ms',conn.prepare(
      "SELECT lease_acquired_at_ms-created_at_ms AS queued, (SELECT MIN(e.created_at_ms) FROM timeline_events e WHERE e.task_id=r.child_task_id AND e.kind='tool_call')-r.created_at_ms AS firstTool, completed_at_ms-lease_acquired_at_ms AS execution FROM subagent_runs r ORDER BY created_at_ms"
    ).all());
    assert.equal(rows.length,2);
    for (const row of rows) assert.ok(row.worker_id && row.status==='completed');
    assert.equal(conn.prepare('SELECT status FROM tasks WHERE id=?').get(taskId).status,'completed');
    const finals = conn.prepare("SELECT event_id,payload_json FROM timeline_events WHERE (task_id=? OR task_id IN (SELECT child_task_id FROM subagent_runs)) AND actor='assistant' AND json_extract(payload_json,'$.status')='completed' ORDER BY event_id").all(taskId);
    conn.close();
    assert.equal(finals.length,3);
    return finals;
  };
  const before = check();
  if (restricted) await require('./phase233-recovery.cjs')(origin,cookie,runs);
  if (center) await center.verify(origin,cookie,local,runs,root);
  if (process.argv.includes('--browser')) await require('./phase22-browser.cjs')(origin,cookie);
  const exited = once(proc,'exit');
  await local('system/exit',{});
  await exited;
  await boot();
  assert(JSON.stringify(check())===JSON.stringify(before));
  console.log('PASS scripted MCP children, parent, restart');
}
run().catch(e => {console.error(e.name, restricted ? 'isolated verification failed' : e.message.slice(0,130), e.stack.split('\n').find(x=>x.includes('phase22-live.cjs:'))); process.exitCode=1;})
  .finally(() => { if(proc?.exitCode === null) proc.kill(); });
