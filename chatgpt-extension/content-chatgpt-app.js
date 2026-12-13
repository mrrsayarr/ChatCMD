// A rendered application mention, not a string starting with "@", is the
// admission condition for a browser child. Never synthesize chip attributes.
(() => {
  const chipSelector = '[app-mention-path],[app-mention-display-name]';
  const menuSelector = '[data-mention-list-scroll-area]';
  const rowSelector = '[data-mention-section-id="plugins"] button[data-plugin-impression-id]';
  const normalize = value => String(value || '').normalize('NFC').trim().replace(/\s+/g, ' ');
  const fail = code => { throw new Error('CHATCMD_APP_' + code); };
  const visible = el => el.isConnected && el.getClientRects().length > 0
    && !el.closest('[hidden],[inert],[aria-hidden="true"]') && getComputedStyle(el).visibility !== 'hidden';

  function candidate(rows, name) {
    const matches = [];
    for (const row of rows) {
      if (!visible(row)) continue;
      const body = row.querySelector('[data-menu-row-content]');
      const labels = body && [...body.querySelectorAll('span')].filter(e =>
        !e.children.length && normalize(e.textContent) && !e.closest('[data-leading-icon-slot]'));
      if (!labels?.length || normalize(labels[0].textContent) !== name) continue;
      // Connection offers have an extra action such as "Bağlan". Refuse
      // unrecognized layouts, regardless of locale, without clicking them.
      if (row.disabled || row.getAttribute('aria-disabled') === 'true' ||
          row.children.length !== 1 || labels.length > 2 ||
          normalize(row.textContent) !== normalize(body.textContent) ||
          row.querySelector('a,button,[role="button"],[data-trailing-icon-slot]')) fail('UNCONFIRMED');
      const id = row.getAttribute('data-plugin-impression-id');
      if (!id || !/^[\w.-]+$/.test(id)) fail('UNCONFIRMED');
      matches.push({ row, id });
    }
    if (matches.length > 1) fail('AMBIGUOUS');
    return matches[0];
  }

  function verified(composer, name, id) {
    const chips = composer?.querySelectorAll(chipSelector);
    if (chips?.length !== 1) return false;
    const chip = chips[0];
    return visible(chip) && chip.getAttribute('contenteditable') === 'false'
      && normalize(chip.getAttribute('app-mention-display-name')) === name
      && chip.getAttribute('app-mention-path') === 'app://' + id;
  }

  function append(composer, text) {
    composer.focus();
    const range = document.createRange();
    range.selectNodeContents(composer);
    range.collapse(false);
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    if (!document.execCommand('insertText', false, text)) fail('UNCONFIRMED');
  }

  async function submit(message, deps, current) {
    const {findComposer, findSendButton, findStopButton, waitFor} = deps;
    const name = normalize(message.connectedApp);
    const expectedId = message.connectedAppId;
    if (typeof expectedId !== 'string' || !/^[a-z0-9_.-]{1,160}$/i.test(expectedId)
        || /^connector_openai_browser$/i.test(expectedId) || /^chrome$/i.test(name)) fail('NOT_CONFIGURED');
    if (!name || name.length > 128 || /[\r\n@]/.test(message.connectedApp)) fail('NOT_CONFIGURED');
    if (!message.requireConnectedApp || message.requestId !== 'subagent:' + message.subagentId + ':' + message.attempt
        || !message.submittedContent.includes('CMDGPT_SUBAGENT_ID=' + message.subagentId + '\n')) fail('UNCONFIRMED');
    function editor() {
      const el = findComposer();
      if (!current() || !el?.isContentEditable || findStopButton()) fail('UNCONFIRMED');
      return el;
    }
    const composer = editor();
    if (normalize(composer.innerText) || composer.querySelector(chipSelector)) fail('UNCONFIRMED');
    append(composer, '@');
    // Do not put the task into the composer until the real picker has opened.
    await waitFor(() => [...document.querySelectorAll(menuSelector)].some(visible),
      3500, 'CHATCMD_APP_PICKER_UNAVAILABLE');
    if (normalize(editor().innerText) !== '@') fail('UNCONFIRMED');
    append(editor(), name);
    let lastRow, since;
    const choice = await waitFor(() => {
      if (normalize(editor().innerText) !== '@' + name) fail('UNCONFIRMED');
      const menus = [...document.querySelectorAll(menuSelector)].filter(visible);
      if (menus.length > 1) fail('AMBIGUOUS');
      const menu = menus[0];
      const result = menu && !menu.querySelector('[aria-busy="true"]') &&
        candidate(menu.querySelectorAll(rowSelector), name);
      if (!result || lastRow !== result.row) {
        lastRow = result?.row;
        since = Date.now();
        return null;
      }
      return Date.now() - since >= 350 && result;
    }, 5000, 'CHATCMD_APP_NOT_FOUND');
    if (choice.id !== expectedId || !current() || !visible(choice.row)
        || choice.row.getAttribute('data-plugin-impression-id') !== expectedId) fail('UNCONFIRMED');
    choice.row.click();
    const ready = await waitFor(() => {
      const el = editor();
      return verified(el, name, choice.id) && el;
    }, 3500, 'CHATCMD_APP_UNCONFIRMED');
    // Append after the real chip. Replacing the composer would erase it.
    append(ready, ' ' + message.submittedContent);
    function sendTarget() {
      const el = editor();
      if (!verified(el, name, choice.id)) fail('UNCONFIRMED');
      const copy = el.cloneNode(true);
      copy.querySelector(chipSelector).remove();
      for (const br of copy.querySelectorAll('br')) br.replaceWith('\n');
      const text = [...copy.childNodes].map(node => node.textContent).join('\n');
      if (normalize(text) !== normalize(message.submittedContent)) return null;
      const button = findSendButton(el);
      return button && visible(button) && !button.disabled && button.getAttribute('aria-disabled') !== 'true' && button;
    }
    await waitFor(sendTarget, 5000, 'CHATCMD_APP_UNCONFIRMED');
    const state = await deps.requestState(message.requestId);
    if (!state.known || !state.active || state.stopRequested || state.hasFinalResponse) fail('UNCONFIRMED');
    const button = sendTarget();
    if (!button || globalThis.ChatCmdTranscript?.latestUser()?.content.includes('[[CHATCMD-REQUEST:' + message.requestId + ']]')) fail('UNCONFIRMED');
    button.click();
    // A vanished composer, generic generating state or unrelated answer is
    // insufficient. No second click or requestSubmit on an uncertain handoff.
    const marker = '[[CHATCMD-REQUEST:' + message.requestId + ']]';
    await waitFor(() => current() && globalThis.ChatCmdTranscript?.latestUser()?.content.includes(marker),
      15000, 'CHATCMD_APP_UNCONFIRMED');
    return { connectedApp: name, selectedConnectedApp: name, selectedAppId: expectedId, submitted: true };
  }
  globalThis.ChatCmdAppPicker = Object.freeze({ version: 2, submit, candidate, verified });
})();
