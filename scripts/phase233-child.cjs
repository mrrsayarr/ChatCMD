// Narrow stdio target for one disposable ChatCMD child. No listener, shell or
// tunnel provisioning. The local endpoint is supplied only in process memory.
'use strict';
const {createInterface} = require('node:readline');
const {randomUUID,createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

const allowed = ['agent_user_message','fs_read_text','agent_turn_complete'];
const safeError = {isError:true,content:[{type:'text',text:'Denied or unverified child operation'}]};
const ok = value => ({content:[{type:'text',text:JSON.stringify(value)}]});
const digest = value => createHash('sha256').update(value).digest('hex');

// Keep this catalog stable for ChatGPT's pre-connection discovery. Runtime
// binding checks below remain authoritative when any tool is actually called.
const catalog = [
  {name:'agent_user_message',description:'Synchronize the registered child marker.',inputSchema:{type:'object',additionalProperties:false,required:['taskId','turnId','content'],properties:{taskId:{type:'string'},turnId:{type:'string'},content:{type:'string',pattern:'^CMDGPT_SUBAGENT_ID=subagent-[0-9a-f-]{36}$'}}}},
  {name:'fs_read_text',description:'Read only fixture.txt, with ChatCMD approval.',inputSchema:{type:'object',additionalProperties:false,required:['taskId','turnId','path'],properties:{taskId:{type:'string'},turnId:{type:'string'},path:{type:'string',const:'fixture.txt'}}}},
  {name:'agent_turn_complete',description:'Finalize with exactly the returned fixture value.',inputSchema:{type:'object',additionalProperties:false,required:['taskId','turnId','content'],properties:{taskId:{type:'string'},turnId:{type:'string'},content:{type:'string',pattern:'^[0-9a-f]{64}$'}}}},
];

async function serve() {
  const discoveryOnly = process.argv.includes('--discovery-only');
  if(discoveryOnly){
    // Discovery must not inspect bindings or make any network request. Reject
    // mixed mode so a typo can never silently turn bound execution into discovery.
    assert(!['CHATCMD_TEST_ENDPOINT','CHATCMD_TEST_RUN','CHATCMD_TEST_FIXTURE','CHATCMD_TEST_DIGEST']
      .some(key=>Object.hasOwn(process.env,key)));
    return serveDiscovery();
  }
  const {CHATCMD_TEST_ENDPOINT:raw, CHATCMD_TEST_RUN:run, CHATCMD_TEST_FIXTURE:file,
    CHATCMD_TEST_DIGEST:expected} = process.env;
  const url = new URL(raw);
  assert(url.protocol==='http:' && url.hostname==='127.0.0.1' && url.port && !url.username && !url.password);
  assert(!url.search && !url.hash && /^\/mcp\/[a-zA-Z0-9._~-]+$/.test(url.pathname));
  assert(/^subagent-[\da-f-]{36}$/.test(run) && /^[0-9a-f]{64}$/.test(expected));
  const root=fs.realpathSync(path.join(__dirname,'../target'));
  function checkFile() {
    const rel=path.relative(root,fs.realpathSync(file)).split(path.sep).join('/');
    assert(/^phase233-[a-zA-Z0-9_-]+\/workspace\/fixture\.txt$/.test(rel));
    assert(fs.realpathSync(file)===path.resolve(file) && fs.statSync(file).nlink===1);
  }
  checkFile();
  const ctx={taskId:'task-'+run,turnId:'turn-'+run};
  const scope=randomUUID();
  let session,sequence=0,phase='init';
  async function rpc(method,params,notify=false) {
    const id=++sequence;
    const res=await fetch(url,{method:'POST',redirect:'error',signal:AbortSignal.timeout(90000),
      headers:{accept:'application/json, text/event-stream','content-type':'application/json',
        ...(session?{'mcp-session-id':session,'mcp-protocol-version':'2025-03-26'}:{})},
      body:JSON.stringify({jsonrpc:'2.0',...(notify?{}:{id}),method,params})});
    assert(res.ok);
    session ||= res.headers.get('mcp-session-id');
    const text=await res.text();
    if(notify)return;
    const reply=JSON.parse(text.split(/\r?\n/).filter(l=>l.startsWith('data:')).at(-1)?.slice(5)||text);
    assert(reply.id===id && !reply.error && reply.result);
    return reply.result;
  }
  async function invoke(name,args) {
    const result=await rpc('tools/call',{name,arguments:args,_meta:{'openai/session':scope}});
    assert(!result.isError);
    return result.structuredContent ?? JSON.parse(result.content[0].text);
  }
  async function handle(method,params) {
    if(method==='initialize' && phase==='init'){
      const init=await rpc('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'chatcmd-fixture',version:'1'}});
      assert(init.protocolVersion==='2025-03-26' && session);
      await rpc('notifications/initialized',{},true);
      const {tools}=await rpc('tools/list',{});
      assert(allowed.every(name=>tools.filter(t=>t.name===name).length===1));
      phase='sync';
      return {protocolVersion:init.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'ChatCMD fixture only',version:'1.0.0'}};
    }
    if(method==='ping')return {};
    if(method==='tools/list' && phase!=='init')return {tools:catalog};
    if(method!=='tools/call')throw Error();
    const {name,arguments:a}=params;
    if(!allowed.includes(name)||!a||a.taskId!==ctx.taskId||a.turnId!==ctx.turnId||
      Object.keys(a).length!==3)return safeError;
    if(name==='agent_user_message' && phase==='sync' && a.content==='CMDGPT_SUBAGENT_ID='+run){
      const v=await invoke(name,{...ctx,content:a.content});
      assert(v.accepted && v.userMessageSynced && v.taskId===ctx.taskId && v.turnId===ctx.turnId);
      phase='read';
      return ok({...ctx,accepted:true,userMessageSynced:true});
    }
    if(name==='fs_read_text' && phase==='read' && a.path==='fixture.txt'){
      checkFile();
      const v=await invoke(name,{...ctx,path:file});
      const value=JSON.stringify(v).match(/\b[0-9a-f]{64}\b/g)?.find(s=>digest(s)===expected);
      assert(value);
      phase='final';
      return ok({content:value});
    }
    if(name==='agent_turn_complete' && phase==='final' && typeof a.content==='string' &&
      /^[0-9a-f]{64}$/.test(a.content) && digest(a.content)===expected){
      const v=await invoke(name,{...ctx,content:a.content,workOutcome:'completed'});
      assert(v.accepted);
      phase='done';
      return ok({...ctx,accepted:true});
    }
    return safeError;
  }
  for await (const line of createInterface({input:process.stdin,crlfDelay:Infinity})){
    let reply={jsonrpc:'2.0',id:null};
    try {
      assert(line.length<16384);
      const msg=JSON.parse(line);
      if(msg.id===undefined)continue;
      assert(msg.jsonrpc==='2.0' && ['string','number'].includes(typeof msg.id));
      reply.id=msg.id;
      reply.result=await handle(msg.method,msg.params||{});
    }catch{reply.error={code:-32600,message:'Request refused or upstream verification failed'};}
    process.stdout.write(JSON.stringify(reply)+'\n');
  }
}

async function serveDiscovery(){
  for await (const line of createInterface({input:process.stdin,crlfDelay:Infinity})){
    let reply={jsonrpc:'2.0',id:null};
    try{
      assert(line.length<16384);
      const msg=JSON.parse(line);
      if(msg.id===undefined)continue;
      assert(msg.jsonrpc==='2.0' && ['string','number'].includes(typeof msg.id));
      reply.id=msg.id;
      if(msg.method==='initialize')reply.result={protocolVersion:'2025-03-26',capabilities:{tools:{}},serverInfo:{name:'ChatCMD fixture only',version:'1.0.0'}};
      else if(msg.method==='ping')reply.result={};
      else if(msg.method==='tools/list')reply.result={tools:catalog};
      else if(msg.method==='tools/call')reply.result=safeError;
      else reply.error={code:-32601,message:'Method unavailable in discovery-only mode'};
    }catch{reply.error={code:-32600,message:'Request refused'};}
    process.stdout.write(JSON.stringify(reply)+'\n');
  }
}
serve().catch(()=>{process.stderr.write('Isolated profile prerequisites missing or invalid\n');process.exitCode=1;});
