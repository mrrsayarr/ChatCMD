const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const test = require('node:test');

const read = (name) => readFileSync(join(__dirname, name), 'utf8');

test('approval UI defaults to English and retains Vietnamese when selected', () => {
  const ui = read('content-chatgpt-approval-ui.js');
  assert.match(ui, /let language = 'en'/);
  assert.match(ui, /language = nextLanguage === 'vi' \? 'vi' : 'en'/);
  assert.match(ui, /tr\('Approval required', 'Xin phê duyệt'\)/);
  assert.match(ui, /tr\('Approve', 'Phê duyệt'\)/);
  assert.match(ui, /render\(message\.items, message\.soundEnabled, message\.language\)/);
});

test('persisted app language is relayed to approval and ChatGPT status UI', () => {
  const background = read('background.js');
  const bridge = read('approval-bridge.js');
  const statusUi = read('content-chatgpt-ui.js');
  assert.match(background, /configureApprovalLanguage\(message\.language\)/);
  assert.match(bridge, /language: approvalLanguage/);
  assert.match(bridge, /approvalLanguage = language === 'vi' \? 'vi' : 'en'/);
  assert.match(statusUi, /language === 'vi'/);
  assert.match(statusUi, /Do not use this ChatGPT tab/);
  assert.match(statusUi, /Return to ChatCMD/);
});
