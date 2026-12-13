const test = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {JSDOM} = require(require.resolve('jsdom',{paths:[join(__dirname,'../web')]}));
const src = readFileSync(join(__dirname,'content-chatgpt-app.js'),'utf8');

function fixture(options = {}) {
  const {window:w} = new JSDOM('<form><div contenteditable="true"></div><button type="button">Gönder</button></form>',{runScripts:'outside-only'});
  const d = w.document;
  w.HTMLElement.prototype.getClientRects = () => [{}];
  Object.defineProperties(w.HTMLElement.prototype, {
    isContentEditable: {get(){return this.getAttribute('contenteditable')==='true';}},
    innerText: {get(){return this.textContent;}},
  });
  const editor = () => d.querySelector('form div');
  const button = d.querySelector('form button');
  const name = options.name || 'OpenCode';
  const id = 'subagent:check:1';
  const message = {connectedApp:name,connectedAppId:options.pin ?? 'connector_123',subagentId:'check',attempt:1,requestId:id,requireConnectedApp:true,
    submittedContent:'Run\nCMDGPT_SUBAGENT_ID=check\n[[CHATCMD-REQUEST:'+id+']]'};
  const events = [];
  let time = 0, last;
  w.Date.now = () => time;
  w.ChatCmdTranscript = {latestUser:()=>last};
  w.eval(src);
  d.execCommand = (op,_,text) => {
    assert.equal(op,'insertText');
    editor().append(text);
    if (text==='@' && !options.unavailable) {
      const menu=d.createElement('div');
      menu.setAttribute('data-mention-list-scroll-area','');
      menu.innerHTML='<div data-mention-section-id="plugins"></div>';
      d.body.append(menu);
      for (const label of options.labels || [name]) {
        const row=d.createElement('button');
        row.dataset.pluginImpressionId=options.rowId || 'connector_123';
        row.innerHTML='<div data-menu-row-content><span></span><span>Yerel araç</span></div>';
        row.querySelector('span').textContent=label;
        if (options.connect) row.append(' Bağlan');
        row.onclick=()=>{
          events.push('select');
          menu.remove();
          if(options.textOnly)return;
          editor().innerHTML='<span contenteditable="false" app-mention-path="app://connector_123"></span> ';
          const chip=editor().firstChild;
          chip.setAttribute('app-mention-display-name',label);
          chip.textContent=label;
          if(options.wrongId)chip.setAttribute('app-mention-path','app://other');
          if(options.rerender)editor().replaceWith(editor().cloneNode(true));
        };
        menu.firstChild.append(row);
      }
    }
    return true;
  };
  button.onclick=()=>{
    events.push('submit');
    last={content:options.unrelated?'unrelated turn':message.submittedContent};
  };
  const deps={findComposer:editor,findSendButton:()=>button,findStopButton:()=>null,
    requestState:async()=>{
      if(options.lostChip)editor().replaceChildren();
      return {known:true,active:!options.stale};
    },
    waitFor:async(fn,ms,error)=>{
      const deadline=time+ms;
      while(time<deadline){const value=fn();if(value)return value;time+=120;}
      throw new Error(error);
    }};
  if (options.draft) editor().textContent='private unsent work';
  if (options.staleChip) {
    const chip=d.createElement('span');
    chip.setAttribute('contenteditable','false');
    chip.setAttribute('app-mention-display-name',options.staleChip.name || name);
    chip.setAttribute('app-mention-path','app://'+(options.staleChip.id || 'connector_old'));
    chip.textContent=options.staleChip.name || name;
    editor().append(chip);
  }
  return {events,editor,run:()=>w.ChatCmdAppPicker.submit(message,deps,()=>true)};
}

for(const name of ['OpenCode','Đọc dự án','İş Alanı']) {
  test('verifies exact app identity through composer rerender: '+name,async()=>{
    const f=fixture({name,rerender:true});
    const result=await f.run();
    assert.equal(result.selectedConnectedApp,name);
    assert.equal(result.selectedAppId,'connector_123');
    assert.equal(result.submitted,true);
    assert.deepEqual(f.events,['select','submit']);
  });
}
for(const [label,options,code] of [
  ['profile without an independent ID',{pin:''},'NOT_CONFIGURED'],
  ['Chrome masquerading as OpenCode',{rowId:'connector_openai_browser'},'UNCONFIRMED'],
  ['browser connector pinned by mistake',{pin:'connector_openai_browser'},'NOT_CONFIGURED'],
  ['browser display name',{name:'Chrome'},'NOT_CONFIGURED'],
  ['matching name but arbitrary app ID',{rowId:'connector_other'},'UNCONFIRMED'],
  ['absent or partial name',{labels:['OpenCode Pro']},'NOT_FOUND'],
  ['ambiguous names',{labels:['OpenCode','OpenCode']},'AMBIGUOUS'],
  ['picker absent',{unavailable:true},'PICKER_UNAVAILABLE'],
  ['connect action',{connect:true},'UNCONFIRMED'],
  ['raw text only',{textOnly:true},'UNCONFIRMED'],
  ['wrong chip id',{wrongId:true},'UNCONFIRMED'],
  ['old matching-name chip without a fresh picker selection',{staleChip:{name:'OpenCode',id:'connector_123'}},'UNCONFIRMED'],
  ['mismatched arbitrary chip',{staleChip:{name:'Other app',id:'connector_123'}},'UNCONFIRMED'],
  ['lost chip at final check',{lostChip:true},'UNCONFIRMED'],
  ['cancelled attempt',{stale:true},'UNCONFIRMED'],
  ['existing draft',{draft:true},'UNCONFIRMED'],
  ['missing profile',{name:'  '},'NOT_CONFIGURED'],
]) test('blocks submission for '+label,async()=>{
  const f=fixture(options);
  await assert.rejects(f.run(),new RegExp('CHATCMD_APP_'+code));
  assert.ok(!f.events.includes('submit'));
  if(options.connect || options.labels || options.rowId) assert.equal(f.events.length,0);
  if(options.draft)assert.equal(f.editor().textContent,'private unsent work');
});
test('an unrelated user turn is never accepted or resubmitted',async()=>{
  const f=fixture({unrelated:true});
  await assert.rejects(f.run(),/CHATCMD_APP_UNCONFIRMED/);
  assert.deepEqual(f.events,['select','submit']);
});
