// Optional diagnostics check. npm install --prefix target/phase22-browser --no-save playwright-core
const { chromium } = require('../target/phase22-browser/node_modules/playwright-core');
const assert = require('node:assert/strict');
const fs = require('node:fs');
module.exports = async function diagnostics(origin,cookie) {
  const browser = await chromium.launch({channel:'chrome',headless:true});
  try {
    const context = await browser.newContext({acceptDownloads:true});
    const i = cookie.indexOf('=');
    await context.addCookies([{name:cookie.slice(0,i),value:cookie.slice(i+1),url:origin,httpOnly:true}]);
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    let release;
    const gate = new Promise(resolve => {release = resolve;});
    await page.route('**/api/local/telemetry/**',async route => { await gate; await route.continue(); });
    const response = await page.goto(origin+'/diagnostics',{waitUntil:'domcontentloaded'});
    assert.equal(response.status(),200);
    try {
      await page.getByText('Loading diagnostics',{exact:false}).first().waitFor();
      console.log('PASS Chrome diagnostics loading');
    } finally { release(); }
    const row = page.locator('.diagnostics-events-table tbody tr').first();
    await row.waitFor();
    await row.press('Enter');
    const exportButton = page.getByRole('button',{name:'Export JSON'});
    await exportButton.waitFor();
    const download = page.waitForEvent('download');
    await exportButton.press('Enter');
    const result = await download;
    const data = JSON.parse(fs.readFileSync(await result.path(),'utf8'));
    assert.equal(data.eventCount,1);
    assert.ok(data.events[0].eventId);
    assert.equal(result.suggestedFilename(),'chatcmd-diagnostic-'+data.events[0].eventId+'.json');
    console.log('PASS Chrome JSON download');
  } finally { await browser.close(); }
};
