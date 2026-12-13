// Node 24+ integration tests. Only a newly created loopback listener and
// disposable workspace are used. No model account, browser or existing DB.
'use strict';
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const {once}=require('node:events'),{spawn}=require('node:child_process');
const {DatabaseSync}=require('node:sqlite'),{setTimeout:delay}=require('node:timers/promises');
const root=fs.mkdtempSync(path.resolve('target/phase25-client-'));
const ws=path.join(root,'workspace'), db=path.join(root,'test.db');
fs.mkdirSync(ws);
const file=path.join(ws,'sample.txt');
const sample=crypto.randomUUID();
fs.writeFileSync(file,sample);
fs.writeFileSync(path.join(ws,'package.json'),JSON.stringify({name:'local-fixture',private:true}));
const prompt='Read sample.txt and run node --version in the isolated test workspace';
let proc,origin,cookie,conn;
async function observeTask(taskId){
  const {chromium}=require('../target/phase22-browser/node_modules/playwright-core');
  const browser=await chromium.launch({channel:'chrome',headless:true});
  try{
    const context=await browser.newContext();
    const i=cookie.indexOf('=');
    await context.addCookies([{name:cookie.slice(0,i),value:cookie.slice(i+1),url:origin,httpOnly:true}]);
    const page=await context.newPage();
    page.setDefaultTimeout(8500);
    await page.goto(origin+'/tasks/'+encodeURIComponent(taskId));
    await page.locator('.turn-bubble.running').first().waitFor();
    console.log('Chrome task running');
    return {page,browser};
  }catch(e){await browser.close();throw e;}
}
async function boot(){
  const net=require('node:net').createServer();
  net.listen(0,'127.0.0.1');await once(net,'listening');
  const port=net.address().port;
  await new Promise(r=>net.close(r));
  origin='http://127.0.0.1:'+port;
  proc=spawn(path.resolve(process.argv[2]),[],{cwd:ws,windowsHide:true,stdio:'ignore',env:{...process.env,
    CHATCMD_BIND:'127.0.0.1',CHATCMD_PORT:String(port),CHATCMD_DB_PATH:db,
    CHATCMD_LOG_PATH:path.join(root,'server.log'),CHATCMD_WEB_DIST:path.resolve('target/phase25-web-dist')}});
  for(let i=0;i<120;i++){
    if(proc.exitCode!==null)throw Error('server failed');
    if(fs.existsSync(db)&&(await fetch(origin+'/ping').catch(()=>null))?.ok)return;
    await delay(100);
  }
  throw Error('startup timeout');
}
async function local(route,body){
  const r=await fetch(origin+'/api/local/'+route,{method:body?'POST':'GET',redirect:'error',
    headers:{'x-chatcmdclient':'local-ui','content-type':'application/json',cookie:cookie||''},
    body:JSON.stringify(body),signal:AbortSignal.timeout(6000)});
  if(!r.ok)throw Error('local HTTP '+r.status);
  cookie=r.headers.get('set-cookie')?.split(';')[0]||cookie;
  return r.json();
}
async function createProfile(name){
  const p=await local('mcp/agents',{name,enabled:true,toolIds:['tool-fs-read','tool-fs_list','tool-command_run']});
  assert(new URL(p.endpoint).origin===origin);
  return p;
}
// Only this test's own database, agent and fixed deterministic actions.
// Never set allow-all, change user permissions or approve an external client.
async function withFixtureApprovals(profile,action){
  const done=new AbortController();
  const started=Date.now();
  const loop=(async()=>{
    while(!done.signal.aborted && Date.now()-started<65000){
      for(const row of conn.prepare("SELECT id FROM tasks WHERE agent_id=? AND status='pending' AND allow_execute IS NULL").all(profile.agent.id)){
        await local('tasks/'+row.id+'/approve-execution',{});
      }
      for(const row of conn.prepare("SELECT a.id,a.task_id,json_extract(a.request_json,'$.summary') summary,json_extract(a.request_json,'$.tool') tool,json_extract(a.request_json,'$.turnId') turnId FROM approvals a JOIN tasks t ON t.id=a.task_id WHERE t.agent_id=? AND a.state='pending'").all(profile.agent.id)){
        assert(['fs_read_text','fs_list','command_run'].includes(row.tool));
        const summary=JSON.parse(row.summary);
        const normalized=p=>process.platform==='win32'?p.replaceAll('\\','/').replace(/^\/\/\?\//,'').toLowerCase():p;
        assert.deepEqual(summary.paths.map(normalized),[normalized(row.tool==='fs_read_text'?file:ws)]);
        if(row.tool==='command_run'){
          const npm=profile.agent.name==='Test npm';
          const arg=Buffer.from(JSON.stringify(npm?'prefix':'--version'));
          const size=Buffer.alloc(8);size.writeBigUInt64LE(BigInt(arg.length));
          assert.equal(summary.command.executable,npm?'npm.cmd':'node');
          assert.equal(summary.command.argumentsSha256,'sha256:'+require('node:crypto').createHash('sha256').update(size).update(arg).digest('hex'));
        }
        await local('tasks/'+row.task_id+'/activities/'+row.id+'/approval',{decision:'allow',turnId:row.turnId});
      }
      await delay(60);
    }
  })();
  try{await Promise.race([action(),loop.then(()=>{throw Error('fixture timeout');})]);}
  finally{done.abort();await loop;}
}
const actions=[['fs_list',{path:ws}],['fs_read_text',{path:file}],['command_run',{executable:'node',arguments:['--version'],cwd:ws}]];
async function openCode(p,mode){
  const dir=path.join(root,mode);fs.mkdirSync(dir);
  const program=[
    'const api=tools["phase22"];',
    'function unwrap(r){const v=typeof r==="string"?JSON.parse(r):r;return v.structuredContent??(v.content?.[0]?.text?JSON.parse(v.content[0].text):v);}',
    'const s=unwrap(await api.agent_user_message({content:'+JSON.stringify(prompt)+'}));',
    'if(!s.userMessageSynced || !s.taskId || !s.turnId)return "missing_context";',
    'const ctx=s.nextCallContext;if(ctx.taskId!==s.taskId||ctx.turnId!==s.turnId||Object.keys(ctx).length!==2)return "context_mismatch";',
    ...(mode==='recover' ? [
      'let denied=false; try {const bad=await api.fs_list({path:'+JSON.stringify(ws)+'});denied=JSON.stringify(bad).includes("user_message_sync_required");} catch(e){denied=String(e).includes("user_message_sync_required");}',
      'if (!denied) return "guard_not_verified";'
    ] : []),
    'for (const [tool,args] of '+JSON.stringify(actions)+'){',
    'const v=unwrap(await api[tool]({...ctx,...args}));',
    'if(v.code || v.error)return "refused";',
    'if(tool==="fs_list"&&!JSON.stringify(v).includes("sample.txt"))return "wrong_list";',
    'if(tool==="fs_read_text"&&!JSON.stringify(v).includes('+JSON.stringify(sample)+'))return "wrong_read";',
    'if(tool==="command_run"&&(v.exitCode!==0||v.stdout.trim()!=='+JSON.stringify(process.version)+'))return "wrong_command";}',
    'const f=unwrap(await api.agent_turn_complete({...ctx,content:"Local client test complete"}));',
    'return f.accepted?"phase22_turn_verified":"no_final";'
  ].join('\n');
  await require('./phase22-opencode.cjs')(dir,p.endpoint,program,prompt);
}
async function codex(p,mode,resume){
  const home=path.join(root,resume?mode+'-new':mode);fs.mkdirSync(home);
  const win=process.platform==='win32';
  const cli=spawn(win?'cmd.exe':'codex',win?['/d','/c','codex.cmd','app-server']:['app-server'],{
    env:{...process.env,CODEX_HOME:home,RUST_LOG:'off'},cwd:ws,windowsHide:true,stdio:['pipe','pipe','ignore']});
  let seq=0,ui;
  const pending=new Map();
  require('node:readline').createInterface({input:cli.stdout}).on('line',line=>{
    let j;try{j=JSON.parse(line);}catch{return;}
    pending.get(j.id)?.(j);
  });
  function request(method,params,notify=false){
    const id=++seq;
    cli.stdin.write(JSON.stringify({method,params,...(notify?{}:{id})})+'\n');
    if(notify)return;
    return new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>reject(Error('timeout '+method)),22000);
      pending.set(id,j=>{clearTimeout(timer);pending.delete(id);
        if(j.error){console.log('Codex',method,j.error.code);reject(Error(method));}
        else resolve(j.result);});
    });
  }
  try{
    await request('initialize',{clientInfo:{name:'phase25',version:'1'},capabilities:{experimentalApi:true}});
    request('initialized',{},true);
    const {thread}=await request('thread/start',{cwd:ws,ephemeral:true,config:{mcp_servers:{probe:{url:p.endpoint,enabled:true}}}});
    async function call(tool,args){
      const v=await request('mcpServer/tool/call',{server:'probe',threadId:thread.id,tool,arguments:args});
      if(v.isError)throw Error('tool rejected '+tool);
      return v.structuredContent??JSON.parse(v.content[0].text);
    }
    const sync=resume??await call('agent_user_message',{content:mode==='npm'?'Check npm.cmd prefix in the isolated test workspace':prompt});
    assert(sync.userMessageSynced && sync.taskId && sync.turnId);
    const ctx={taskId:sync.taskId,turnId:sync.turnId};
    assert.deepEqual(sync.nextCallContext,ctx);
    if(mode==='reconnect'&&!resume){
      const closed=once(cli,'close');
      cli.stdin.end();
      await closed;
      return codex(p,mode,sync);
    }
    if(mode==='ui'){
      ui=await observeTask(sync.taskId);
      await call('agent_progress',{...ctx,message:'Checking isolated fixture'});
    }
    if(mode==='npm'){
      const v=await call('command_run',{...ctx,executable:'npm.cmd',arguments:['prefix'],cwd:ws});
      console.log('npm prefix',v.exitCode,'cwd matches',v.stdout.trim()===ws);
      assert(v.exitCode===0 && path.resolve(v.stdout.trim()).toLowerCase()===ws.toLowerCase());
    }else for(const [name,args] of actions){
      const v=await call(name,{...ctx,...args});
      assert(name==='command_run'?v.exitCode===0&&v.stdout.trim()===process.version:JSON.stringify(v).includes(name==='fs_list'?'sample.txt':sample));
    }
    assert((await call('agent_turn_complete',{...ctx,content:'Local Codex test complete'})).accepted);
    if(ui){
      const completed=()=>ui.page.locator('.turn-bubble.completed').filter({hasText:'Local Codex test complete'}).first().waitFor();
      await completed();
      await ui.page.reload();await completed();
      console.log('Chrome task completed and reloaded');
    }
  }finally{if(!cli.stdin.writableEnded)cli.stdin.end();if(ui)await ui.browser.close();}
}
async function run(){
  assert(process.argv.length>3 && process.argv.slice(3).every(mode=>['recover','explicit','codex','npm','ui','reconnect'].includes(mode)));
  console.log('Test ID',path.basename(root));await boot();
  const password=crypto.randomUUID()+'aB4!';
  await local('auth/setup',{password,confirmPassword:password});
  conn=new DatabaseSync(db,{readOnly:true});
  let errors=0;
  for(const mode of process.argv.slice(3)){
    const p=await createProfile('Test '+mode);
    try{await withFixtureApprovals(p,()=>['npm','codex','ui','reconnect'].includes(mode)?codex(p,mode):openCode(p,mode));}
    catch(e){console.log('FAIL',mode,e.name,e.stack.split('\n').find(l=>l.includes('phase25-clients.cjs:'))?.trim());errors++;}
    const rows=conn.prepare("SELECT kind,task_id,turn_id,session_id,json_extract(payload_json,'$.tool') tool,json_extract(payload_json,'$.status') status FROM timeline_events WHERE task_id IN (SELECT id FROM tasks WHERE agent_id=?) AND kind IN ('tool_result','status') ORDER BY created_at_ms").all(p.agent.id);
    const successful=rows.filter(r=>r.status==='succeeded');
    const tasks=conn.prepare('SELECT status FROM tasks WHERE agent_id=?').all(p.agent.id);
    console.log(mode,'receipts',successful.map(r=>r.tool),'distinct identities',new Set(successful.map(r=>[r.task_id,r.turn_id,r.session_id].join('/'))).size,'tasks',tasks.map(t=>t.status));
    const expected=mode==='ui'?'agent_user_message,agent_progress,fs_list,fs_read_text,command_run,agent_turn_complete':mode==='npm'?'agent_user_message,command_run,agent_turn_complete':'agent_user_message,fs_list,fs_read_text,command_run,agent_turn_complete';
    const ok=successful.map(r=>r.tool).join(',')===expected
      &&new Set(successful.map(r=>[r.task_id,r.turn_id,r.session_id].join('/'))).size===1
      &&tasks.length===1&&tasks[0].status==='completed'&&rows.some(r=>r.tool==='agent_turn_complete'&&r.status==='completed');
    if(!ok)errors++;
    const read=()=>conn.prepare("SELECT operation,task_id,turn_id,request_id,duration_ms,error_code,details_json FROM telemetry_events WHERE agent_id=? AND kind='tool_call' ORDER BY occurred_at_ms").all(p.agent.id);
    let events=read();
    for(let n=0;n<60 && events.length<(mode==='recover'?6:expected.split(',').length);n++){await delay(50);events=read();}
    const accepted=events.filter(e=>!e.error_code);
    const rejected=events.filter(e=>e.error_code);
    const sessions=new Set(accepted.map(e=>JSON.parse(e.details_json??'{}').logicalSessionRef));
    const transports=new Set(accepted.map(e=>JSON.parse(e.details_json??'{}').transportRef));
    console.log(mode,'ms',events.map(e=>[e.operation,e.duration_ms,e.error_code]),'logical',sessions.size,'transport',transports.size,'transport available',!![...transports][0]);
    if(transports.size!==(mode==='reconnect'?2:1)||![...transports][0]||accepted.length!==expected.split(',').length||accepted.some(e=>e.task_id!==successful[0]?.task_id||e.turn_id!==successful[0]?.turn_id)
       ||sessions.size!==1||![...sessions][0]||new Set(events.map(e=>e.request_id)).size!==events.length
       ||rejected.length!==(mode==='recover'?1:0)||rejected.some(e=>e.error_code!=='user_message_sync_required'||JSON.parse(e.details_json).logicalSessionRef))errors++;
  }
  const completed=()=>conn.prepare("SELECT task_id,turn_id,event_id FROM timeline_events WHERE actor='assistant' AND json_extract(payload_json,'$.status')='completed' ORDER BY event_id").all();
  const before=completed();
  const exit=once(proc,'exit');await local('system/exit',{});await exit;
  await boot();
  cookie=undefined;
  await local('auth/login',{password});
  assert.deepEqual(completed(),before);
  assert.equal(before.length,process.argv.slice(3).length);
  console.log('Restart preserved',before.length,'finalizers');
  conn.close();
  const stopped=once(proc,'exit');await local('system/exit',{});await stopped;
  process.exitCode=errors?1:0;
}
run().catch(e=>{console.error(e.name,e.stack.split('\n').find(l=>l.includes('phase25-clients.cjs:')));process.exitCode=1;})
  .finally(()=>{if(proc?.exitCode===null)proc.kill();});

