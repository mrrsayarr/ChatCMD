const test = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const path = require('node:path');

function fixture() {
  const url = 'https://chatgpt.com/c/owned';
  const sender = { tab: { id: 7, url }, frameId: 0, url };
  const origin = 'http://127.0.0.1:8080';
  const context = { tabId: 7, localBaseUrl: origin };
  const request = { id: 'req', taskId: 'owned', conversationId: 'owned', status: 'running' };
  const posted = [], sent = [];
  const emit = async (tab, msg) => sent.push({ tab, msg });
  const bindings = {};
  const env = vm.createContext({
    URL, WebSocket: { OPEN: 1 }, chrome: { tabs: { sendMessage: emit },
      storage: { session: { get: async () => bindings } } },
    SUBAGENT_PREFIX:'child:', localOrigin: x => new URL(x).origin, isChatGptUrl: x => new URL(x).origin === 'https://chatgpt.com',
    conversationIdFromUrl: x => x?.split('/c/')[1], isProvisionalConversationId: () => false,
    chatGptTabs: async () => [{id:7},{id:8}], sendToChatGpt: emit,
    requestContext: async id => id === 'req' ? context : null,
    getJson: async () => request, postJson: async (...args) => posted.push(args),
    subagentHeartbeatState: async () => ({ active:true, attempt:2, status:'running' }),
  });
  const code = fs.readFileSync(path.join(__dirname, 'approval-bridge.js'), 'utf8');
  vm.runInContext(code.replace('void startApprovalBridge();','') + '\napprovalSocket = {readyState:1};globalThis.queue=approvalItems;',env);
  function add(taskId,ms=60000,kind='conversation') {
    const item = {key:kind+':'+taskId,kind,taskId,deadlineUtc:new Date(Date.now()+ms).toISOString()};
    env.queue.set(item.key,item);return item;
  }
  const state = async (who=sender,id='req') => (await env.approvalBridgeState(who,id)).items;
  return {env,sender,context,request,bindings,add,state,sent,posted};
}

test('ordinary tabs never receive queue contents on startup or broadcast',async()=>{
  const {env,add,state,sent,sender}=fixture();
  add('unrelated');
  await env.broadcastApprovalState();
  assert(!sent.some(({msg})=>msg.items?.length));
  assert.equal((await state(sender,null)).length,0);
});
test('only the owning active tab sees unexpired requests for its task',async()=>{
  const {add,state,request,sender,context}=fixture();
  add('other');add('owned');add('owned',-10,'activity');
  assert.deepEqual(Array.from(await state(),i=>i.taskId),['owned']);
  assert.equal((await state({...sender,tab:{...sender.tab,id:8}})).length,0);
  assert.equal((await state({...sender,frameId:1})).length,0);
  assert.equal((await state({...sender,url:'https://chatgpt.com/'})).length,0);
  request.status='completed';assert.equal((await state()).length,0);
  request.status='running';request.hasFinalResponse=true;assert.equal((await state()).length,0);
  request.hasFinalResponse=false;context.localBaseUrl='http://localhost:9999';assert.equal((await state()).length,0);
});
test('a decision must use a current queue entry and authenticated tab binding',async()=>{
  for(const decision of ['allow','reject']){
    const {add,env,sender,posted,state}=fixture();
    const item=add('owned'), msg={decision,item,requestId:'req'};
    await assert.rejects(env.resolveGlobalApproval(msg,{...sender,tab:{...sender.tab,id:8}}));
    await assert.rejects(env.resolveGlobalApproval({...msg,item:{...item,taskId:'other'}},sender));
    assert.equal(posted.length,0);
    await env.resolveGlobalApproval(msg,sender);
    assert.equal(posted.length,1);assert.equal((await state()).length,0);
    await assert.rejects(env.resolveGlobalApproval(msg,sender));
  }
});
test('subagent approval follows the bound child and attempt only',async()=>{
  const {add,state,bindings,context}=fixture();
  Object.assign(context,{mode:'subagent',subagentId:'child',attempt:2,childTaskId:'owned'});
  bindings['child:child']={tabId:7,attempt:2,requestId:'req'};
  add('parent');add('owned',60000,'activity');
  assert.deepEqual(Array.from(await state(),i=>i.taskId),['owned']);
  bindings['child:child'].attempt=3;assert.equal((await state()).length,0);
});
test('disconnect and failed resync drop the stale cache',async()=>{
  const {env,state,add}=fixture();add('owned');
  env.getJson=async()=>{throw Error('offline')};
  await env.resyncApprovalQueue();assert.equal(env.queue.size,0);assert.equal((await state()).length,0);
});

test('resolved, expired and terminal conversations cannot reappear on resync',async()=>{
  const {env,state,request}=fixture();
  const task={id:'owned',status:'pending',allowExecute:null,approvalDeadlineUtc:new Date(Date.now()+5000).toISOString()};
  env.getJson=async (_,url)=>url.includes('/requests/')?request:url.includes('/tasks/approvals/')?[task]:[];
  await env.resyncApprovalQueue();assert.equal((await state()).length,1);
  for(const allowExecute of [true,false]){
    task.allowExecute=allowExecute;
    await env.handleApprovalEvent({type:'conversation.approval_resolved',taskId:'owned'});
    assert.equal((await state()).length,0);
  }
  task.allowExecute=null;task.status='completed';await env.resyncApprovalQueue();
  assert.equal((await state()).length,0);
  task.status='pending';task.approvalDeadlineUtc=new Date(Date.now()-100).toISOString();
  await env.resyncApprovalQueue();assert.equal((await state()).length,0);
});
test('stale reads cannot restore an older queue or a released request',async()=>{
  const {env,state,add,request}=fixture();
  add('owned');
  env.getJson=async()=>{env.requestContext=async()=>null;return request};
  assert.equal((await state()).length,0);
  let release;
  env.getJson=async(_,url)=>url.includes('/tasks/approvals/')?new Promise(r=>{release=r}):[];
  const old=env.resyncApprovalQueue();
  env.getJson=async()=>[];
  await env.resyncApprovalQueue();
  release([{id:'owned',status:'pending',allowExecute:null,approvalDeadlineUtc:new Date(Date.now()+60000).toISOString()}]);
  await old;assert.equal(env.queue.size,0);
});
