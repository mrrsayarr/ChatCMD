'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const {spawn}=require('node:child_process');
const {createInterface}=require('node:readline');
const {once}=require('node:events');
const {join}=require('node:path');

const script=join(__dirname,'phase233-child.cjs');
function start(args=[],env={SystemRoot:process.env.SystemRoot}){
  const child=spawn(process.execPath,[script,...args],{windowsHide:true,stdio:['pipe','pipe','pipe'],env});
  const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
  let seq=0;
  return {child,async rpc(method,params={}){
    const id=++seq;
    child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    const {value:line}=await lines.next();
    assert(line,`stdio closed at ${method}`);
    const reply=JSON.parse(line);
    assert.equal(reply.id,id);
    return reply;
  }};
}
async function stop(child){const exited=once(child,'exit');child.stdin.end();return exited;}

test('discovery needs no binding and refuses every tool call',async()=>{
  const {child,rpc}=start(['--discovery-only']);
  const initialized=await rpc('initialize');
  assert.deepEqual(initialized.result.capabilities,{tools:{}});
  const tools=(await rpc('tools/list')).result.tools;
  assert.deepEqual(tools.map(t=>t.name),['agent_user_message','fs_read_text','agent_turn_complete']);
  for(const tool of tools){
    const reply=await rpc('tools/call',{name:tool.name,arguments:{taskId:'task-x',turnId:'turn-x'}});
    assert.equal(reply.result.isError,true,tool.name);
  }
  const [code]=await stop(child);
  assert.equal(code,0);
});

test('invalid binding fails closed without discovery fallback',async()=>{
  const env={SystemRoot:process.env.SystemRoot,CHATCMD_TEST_ENDPOINT:'not a valid endpoint',
    CHATCMD_TEST_RUN:'not-a-run',CHATCMD_TEST_FIXTURE:'not-a-fixture',CHATCMD_TEST_DIGEST:'not-a-digest'};
  const {child,rpc}=start([],env);
  const exited=once(child,'exit');
  child.stdin.end(JSON.stringify({jsonrpc:'2.0',id:1,method:'initialize'})+'\n');
  const [code]=await exited;
  assert.notEqual(code,0);
});

test('discovery rejects mixed bound and unbound configuration',async()=>{
  const env={SystemRoot:process.env.SystemRoot,CHATCMD_TEST_ENDPOINT:'http://127.0.0.1:1/mcp/nope'};
  const {child}=start(['--discovery-only'],env);
  const exited=once(child,'exit');
  child.stdin.end();
  const [code]=await exited;
  assert.notEqual(code,0);
});
