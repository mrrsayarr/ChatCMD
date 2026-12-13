// Probe external CLI tool projection with a loopback-only scripted provider.
// No real inference. Exercise a synthetic turn only on the isolated test server.
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const http = require('node:http');
const path = require('node:path');
// This program is sent only to the CLI's Code Mode runtime.
const turnProgram = `
  const api = tools["phase22"];
  const raw = await api.agent_user_message({content:"Isolated integration check"});
  function unwrap(result) {
    const value = typeof result === "string" ? JSON.parse(result) : result;
    return value.structuredContent ?? (value.content?.[0]?.text ? JSON.parse(value.content[0].text) : value);
  }
  const sync = unwrap(raw);
  if (!sync.taskId || !sync.turnId || !sync.userMessageSynced) return "missing_context";
  const ctx = {taskId:sync.taskId, turnId:sync.turnId};
  const wait = unwrap(await api.agent_subagent_wait({...ctx,timeoutMs:250}));
  if (!wait.allFinished) return "unfinished";
  const final = unwrap(await api.agent_turn_complete({...ctx,content:"Phase22 CLI probe finished"}));
  return final.accepted ? "phase22_turn_verified" : "unverified";
`;

module.exports = async function probe(root,endpoint,program=turnProgram, prompt="probe") {
  let confirmed = false, calls = 0, offered = [], returned = false, requests = 0;
  const server = http.createServer(async (req,res) => {
    let raw = '';
    for await (const chunk of req) raw += chunk;
    const data = JSON.parse(raw || '{}');
    requests++;
    const catalog = (data.tools || []).map(t=>t.function?.name || t.name || '');
    const codeMode = catalog.includes('execute') && /phase22 \(\d+ tools/.test(raw);
    if (codeMode) console.log('Code Mode',raw.match(/phase22 \(\d+ tools[^)]*\)/)?.[0]);
    const names = catalog.filter(n=>n.includes('agent_'));
    if (names.length) offered = names;
    const tool = codeMode ? 'execute' : undefined;
    const reply = data.messages?.find(m=>m.role==='tool');
    if (reply) {
      returned = true;
      confirmed = JSON.stringify(reply).includes('phase22_turn_verified');
    }
    const use = tool && !reply && calls++ === 0;
    const delta = use ? {role:'assistant',tool_calls:[{index:0,id:'call_probe',type:'function',
      function:{name:tool, arguments:JSON.stringify({code:program})}}]} : {role:'assistant',content:'Probe finished.'};
    res.writeHead(200,{'content-type':'text/event-stream'});
    for (const choice of [{index:0,delta,finish_reason:null},{index:0,delta:{},finish_reason:use?'tool_calls':'stop'}]) {
      res.write('data: '+JSON.stringify({id:'chatcmpl-probe',object:'chat.completion.chunk',created:1,model:'probe',choices:[choice]})+'\n\n');
    }
    res.end('data: [DONE]\n\n');
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  try {
    const config = {
      provider:{fixture:{npm:'@ai-sdk/openai-compatible',name:'Local fixture',
        options:{baseURL:'http://127.0.0.1:'+server.address().port+'/v1',apiKey:'fixture'},models:{probe:{name:'probe'}}}},
      model:'fixture/probe',small_model:'fixture/probe',enabled_providers:['fixture'],
      mcp:{phase22:{type:'remote',url:endpoint,enabled:true,oauth:false}},
    };
    const env = { ...process.env, HOME:root, USERPROFILE:root, XDG_DATA_HOME:path.join(root,'data'),
      XDG_CONFIG_HOME:path.join(root,'config'),XDG_CACHE_HOME:path.join(root,'cache'),XDG_STATE_HOME:path.join(root,'state'),
      OPENCODE_CONFIG_CONTENT:JSON.stringify(config),OPENCODE_DISABLE_AUTOUPDATE:'true',OPENCODE_DISABLE_PROJECT_CONFIG:'true',
      OPENCODE_DISABLE_MODELS_FETCH:'true',OPENCODE_DISABLE_DEFAULT_PLUGINS:'true' };
    delete env.OPENCODE_CONFIG;
    delete env.OPENCODE_CONFIG_DIR;
    const win = process.platform==='win32';
    const args = ['run','--standalone','--log-level','none','--model','fixture/probe','--format','json',prompt];
    const child=spawn(win?'cmd.exe':'opencode',win?['/d','/c','opencode.cmd',...args]:args,
      {cwd:root,env,stdio:['ignore','pipe','pipe'],windowsHide:true,timeout:40000});
    let output='';
    child.stdout.on('data',b=>output+=b);
    child.stderr.on('data',b=>output+=b);
    const [code]=await once(child,'close');
    console.log('OpenCode probe', {code,requests,offered,returned,
      eventTypes: [...output.matchAll(/"type":"([a-z_]+)"/g)].map(m=>m[1]).slice(0,12),
      flags: ['not found','invalid','failed','unsupported','unknown','permission','provider','model','timeout'].filter(k=>output.toLowerCase().includes(k)),
      confirmed,
      syncRejected:output.includes('user_message_sync_required'),
      errors:[...new Set(output.match(/\b\w+Error\b/g)||[])]});
    if (code !== 0 || !returned || !confirmed) throw Error('OpenCode lifecycle probe unverified');
  } finally { server.closeAllConnections(); server.close(); }
};
