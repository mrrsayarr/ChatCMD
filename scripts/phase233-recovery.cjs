// Disposable Chrome profile and authenticated test server only. Disconnect
// a single management WebSocket, leaving the user's Chrome and network alone.
const {chromium}=require('../target/phase22-browser/node_modules/playwright-core');
const assert=require('node:assert/strict');

module.exports=async function recovery(origin,cookie,runs) {
  assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(origin));
  const browser=await chromium.launch({channel:'chrome',headless:true});
  try {
    const context=await browser.newContext();
    const i=cookie.indexOf('=');
    await context.addCookies([{name:cookie.slice(0,i),value:cookie.slice(i+1),url:origin,httpOnly:true}]);
    const page=await context.newPage();
    page.setDefaultTimeout(12000);
    let first,connections=0;
    await page.routeWebSocket('**/ws',socket=>{
      connections++;
      socket.connectToServer();
      first ||= socket;
    });
    await page.goto(origin+'/diagnostics');
    const online=page.locator('.diag-live[data-live="true"]');
    await online.waitFor();
    await page.getByRole('button',{name:'Subagent timeline',exact:true}).click();
    for (const run of runs) await page.getByText(run.subagentId,{exact:true}).waitFor();
    const next=page.waitForResponse(r=>r.url().startsWith(origin+'/api/local/telemetry/summary') && r.ok());
    const start=performance.now();
    await first.close({code:1001,reason:'test socket only'});
    await page.locator('.diag-live[data-live="false"]').waitFor();
    await online.waitFor();
    await next;
    assert(connections>=2);
    console.log('Diagnostics recovery ms',Math.round(performance.now()-start));
    for (const run of runs) await page.getByText(run.subagentId,{exact:true}).waitFor();
    assert.equal(await page.locator('.diag-run').count(),2);
    console.log('PASS Chrome Diagnostics websocket reconnect, refreshed summary and two unique runs');
  } finally { await browser.close(); }
};
