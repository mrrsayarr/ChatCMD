// Scripted stdio client, never a live ChatGPT claim. Disposable server only.
const {spawn}=require('node:child_process');
const {createInterface}=require('node:readline');
const {once}=require('node:events');
const {createHash}=require('node:crypto');
const {join}=require('node:path');
const {DatabaseSync}=require('node:sqlite');
const {setTimeout:delay}=require('node:timers/promises');
const assert=require('node:assert/strict');

module.exports=async function check({endpoint,run,file,db,local,value}) {
  // Catalog discovery is a separate no-credential process. Ensure the actual
  // bound adapter presents the identical stable schemas before testing calls.
  const discovery=spawn(process.execPath,[join(__dirname,'phase233-child.cjs'),'--discovery-only'],{
    windowsHide:true,stdio:['pipe','pipe','ignore'],env:{SystemRoot:process.env.SystemRoot}});
  const discoveryLines=createInterface({input:discovery.stdout})[Symbol.asyncIterator]();
  async function discover(method,params={}){
    discovery.stdin.write(JSON.stringify({jsonrpc:'2.0',id:method,method,params})+'\n');
    const {value:line}=await discoveryLines.next();
    if(!line)throw Error('discovery stdio closed at '+method);
    const reply=JSON.parse(line);
    if(reply.error)throw Error('discovery refusal at '+method);
    return reply.result;
  }
  await discover('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'catalog-check',version:'1'}});
  const discoveryCatalog=(await discover('tools/list')).tools;
  const discoveryExit=once(discovery,'exit');
  discovery.stdin.end();
  await discoveryExit;

  const child=spawn(process.execPath,[join(__dirname,'phase233-child.cjs')],{
    windowsHide:true,stdio:['pipe','pipe','ignore'],
    env:{SystemRoot:process.env.SystemRoot,CHATCMD_TEST_ENDPOINT:endpoint,CHATCMD_TEST_RUN:run.subagentId,
      CHATCMD_TEST_FIXTURE:file,CHATCMD_TEST_DIGEST:createHash('sha256').update(value).digest('hex')}});
  const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
  let seq=0;
  async function rpc(method,params={}){
    const id=++seq;
    child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    const {value:line}=await lines.next();
    if(!line)throw Error('stdio closed at '+method);
    const reply=JSON.parse(line);
    if(reply.id!==id || reply.error)throw Error('stdio refusal at '+method+' #'+id);
    return reply.result;
  }
  const ctx={taskId:run.childTaskId,turnId:'turn-'+run.subagentId};
  const call=(name,args)=>rpc('tools/call',{name,arguments:{...ctx,...args}});
  try{
    const init=await rpc('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'local-probe',version:'1'}});
    assert(init.capabilities.tools);
    child.stdin.write(JSON.stringify({jsonrpc:'2.0',method:'notifications/initialized'})+'\n');
    const boundCatalog=(await rpc('tools/list')).tools;
    assert.deepEqual(boundCatalog,discoveryCatalog);
    const list=boundCatalog.map(t=>t.name);
    assert.deepEqual(list,['agent_user_message','fs_read_text','agent_turn_complete']);
    console.log('Restricted stdio catalog',list);
    const marker='CMDGPT_SUBAGENT_ID='+run.subagentId;
    assert((await call('agent_user_message',{content:marker,taskId:'wrong'})).isError);
    assert((await call('fs_read_text',{path:'fixture.txt'})).isError);
    const sync=await call('agent_user_message',{content:marker});
    assert(JSON.parse(sync.content[0].text).userMessageSynced);
    console.log('Scripted MCP synchronization accepted');
    for(const [name,args] of [['fs_read_text',{path:'other.txt'}],['fs_read_text',{path:'fixture.txt',other:true}],
      ['command_run',{}],['agent_subagent_start',{}],['agent_turn_complete',{content:'invalid'}]]){
      assert((await call(name,args)).isError);
    }
    const conn=new DatabaseSync(db,{readOnly:true});
    const pending=call('fs_read_text',{path:'fixture.txt'});
    let row;
    try {
      for(let i=0;i<100&&!row;i++){
        row=conn.prepare("SELECT id FROM approvals WHERE task_id=? AND state='pending' AND json_extract(request_json,'$.tool')='fs_read_text' AND json_extract(request_json,'$.turnId')=?").get(ctx.taskId,ctx.turnId);
        if(!row)await delay(75);
      }
    }finally{conn.close();}
    // Only the isolated, script-owned test queue. Never a user or platform approval.
    assert(row);
    await local('tasks/'+ctx.taskId+'/activities/'+row.id+'/approval',{decision:'allow',turnId:ctx.turnId});
    const read=await pending;
    assert(JSON.parse(read.content[0].text).content===value);
    console.log('Single-file MCP read matched private random sample');
    assert((await call('agent_turn_complete',{content:'0'.repeat(64)})).isError);
    assert(JSON.parse((await call('agent_turn_complete',{content:value})).content[0].text).accepted);
    assert((await call('fs_read_text',{path:'fixture.txt'})).isError);
    console.log('Scripted finalizer accepted, replay refused');
    const exited=once(child,'exit');
    child.stdin.end();
    await exited;
  }finally{if(child.exitCode===null)child.kill();}
};
