// Optional module for the existing isolated HTTP harness. Use --diagnostics [--bench].
const { chromium } = require('../target/phase22-browser/node_modules/playwright-core');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

exports.benchmark = async (parent,ctx,local) => {
  const samples = [[],[]];
  const call = () => parent('agent_subagent_wait',{...ctx,timeoutMs:250});
  for(let i=0;i<5;i++) await call();
  // Alternate ABBA blocks. Same task, connection, permissions and call in both groups.
  for(const loaded of [0,1,1,0,1,0,0,1]) {
    for(let i=0;i<10;i++) {
      const reads=loaded && i%5===0 ? Promise.all(['summary','events?pageSize=50','health','timeline'].map(k=>local('telemetry/'+k))) : Promise.resolve();
      const start=performance.now();
      const result=await call();
      samples[loaded].push(performance.now()-start);
      assert.equal(result.allFinished,true);
      await reads;
    }
  }
  for (const group of samples) {
    group.sort((a,b)=>a-b);
    console.log('BENCH',JSON.stringify({loaded:group===samples[1],n:group.length,mean:group.reduce((a,b)=>a+b,0)/group.length,
      median:(group[19]+group[20])/2,p95:group[37],max:group.at(-1)}));
  }
};
exports.pending = async (origin,cookie,local) => {
  for (const route of ['health','timeline','events','summary']) {
    const url=origin+'/api/local/telemetry/'+route;
    for(const [headers,status] of [[{},403],[{'x-chatcmdclient':'local-ui'},401],
      [{'x-chatcmdclient':'chatgpt-extension'},403],[{'x-chatcmdclient':'local-ui',cookie,origin:'https://invalid.example'},403]]) {
      assert.equal((await fetch(url,{headers})).status,status,route);
    }
  }
  const health=await local('telemetry/health');
  assert.equal(health.pendingSubagents,2);
  assert.equal(health.checks.sqlite,'Healthy');
  assert.equal(health.checks.mcp,'Unknown');
  const pending=await local('telemetry/timeline?executionMode=extensionFallback');
  assert.equal(pending.total,2);
  for(const row of pending.items) {
    assert.equal(row.workerId,null);
    assert.ok(row.events.some(e=>e.stage==='child_reserved'));
    assert.ok(!row.events.some(e=>e.stage==='worker_claimed'));
  }
  console.log('PASS protected diagnostics and pending state');
};
exports.verify = async (origin,cookie,local,runs,root) => {
  const query=await local('telemetry/timeline?childTaskId='+runs[0].childTaskId+'&category=AUTHORIZATION');
  assert.equal(query.total,1);
  const run=query.items[0];
  const stages=run.events.map(e=>e.stage);
  console.log('STAGES',stages.join(','));
  for(const stage of ['parent_created','child_reserved','browser_queued','awaiting_mcp_sync','browser_tab_assigned','worker_claimed','mcp_synced','finalizer_received','child_completed','parent_wait_returned']) assert.ok(stages.includes(stage),stage);
  assert.ok(run.events.every(e=>e.stage==='browser_tab_assigned'||!('tabId' in e)));
  assert.equal(run.events.find(e=>e.stage==='browser_tab_assigned').tabId,23);
  assert.ok(run.events.every((e,i,a)=>!i||e.atMs>=a[i-1].atMs));
  assert.ok(!JSON.stringify(query).includes('verified fixture'));
  const summary=await local('telemetry/summary');
  console.log('PROFILE',JSON.stringify(summary.tools.find(t=>t.tool==='agent_subagent_wait')));
  const browser=await chromium.launch({channel:'chrome',headless:true});
  try {
    const context=await browser.newContext({acceptDownloads:true});
    const i=cookie.indexOf('=');
    await context.addCookies([{name:cookie.slice(0,i),value:cookie.slice(i+1),url:origin,httpOnly:true}]);
    const page=await context.newPage();
    const errors=[];
    page.on('pageerror',e=>errors.push(e.name));
    page.setDefaultTimeout(8000);
    assert.equal((await page.goto(origin+'/diagnostics')).status(),200);
    const tab=name=>page.locator('.diag-tabs').getByRole('button',{name,exact:true}).press('Enter');
    const exportButton=page.getByRole('button',{name:'Export snapshot'});
    await page.locator('.diagnostics-events-table tbody tr').first().waitFor();
    await exportButton.waitFor();
    const download=page.waitForEvent('download');
    await exportButton.press('Enter');
    const snapshot=JSON.parse(fs.readFileSync(await (await download).path(),'utf8'));
    assert.ok(snapshot.totals.calls>0 && snapshot.eventCount>0 && snapshot.health.schemaVersion===27);
    assert.ok(!/verified fixture|Synthetic early answer|\/mcp\/|password|cookie|details_json/i.test(JSON.stringify(snapshot)));
    for(const [name,selector] of [['Overview','.metric-card'],['MCP performance','.diagnostics-profiler tbody tr'],
      ['Subagent timeline','.diag-run summary'],['Errors','.diagnostics-events-table tbody tr'],['Health checks','.diag-check']]) {
      await tab(name);
      const first=page.locator(selector).first();
      await first.waitFor();
      if(name==='Subagent timeline'||name==='Errors') await first.press('Enter');
      if(name==='Errors')await page.locator('.diagnostics-troubleshooting').waitFor();
      if(name==='MCP performance')await page.locator('.diagnostics-profiler-toggle').first().press('Enter');
      for (const width of [1440,768,390]) {
        await page.setViewportSize({width,height:900});
        const actual=await page.evaluate(()=>document.documentElement.scrollWidth);
        assert.ok(actual<=width,name+' '+width+' overflow '+actual);
        if (width===1440 && name==='Overview') await page.screenshot({path:path.join(root,'overview.png')});
      }
      console.log('PASS Chrome',name,'1440/768/390');
    }
    assert.deepEqual(errors,[]);
  } finally {await browser.close();}
};
