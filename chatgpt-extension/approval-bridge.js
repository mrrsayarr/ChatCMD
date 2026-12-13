const APPROVAL_BASE_URL_KEY = 'chatcmd-approval-base-url';
const DEFAULT_APPROVAL_BASE_URL = 'http://127.0.0.1:8080';
const approvalItems = new Map();
let approvalBaseUrl = DEFAULT_APPROVAL_BASE_URL;
let approvalSocket = null;
let approvalReconnectTimer = null;
let approvalReconnectAttempt = 0;
let approvalConnectionGeneration = 0;
let approvalRevision = 0;

function clearApprovalQueue() {
  approvalRevision++;
  approvalItems.clear();
  void broadcastApprovalState().catch(() => undefined);
}
let approvalSoundEnabled = true;
let approvalLanguage = 'en';

async function startApprovalBridge() {
  const stored = await chrome.storage.local.get(APPROVAL_BASE_URL_KEY);
  const configured = stored[APPROVAL_BASE_URL_KEY];
  if (configured) {
    try { approvalBaseUrl = localOrigin(configured); } catch { /* use default */ }
  }
  connectApprovalSocket();
}

async function configureApprovalBridge(value) {
  if (!value) return;
  const next = localOrigin(value);
  if (next === approvalBaseUrl) return;
  clearApprovalQueue();
  approvalBaseUrl = next;
  await chrome.storage.local.set({ [APPROVAL_BASE_URL_KEY]: next });
  approvalConnectionGeneration += 1;
  if (approvalReconnectTimer) clearTimeout(approvalReconnectTimer);
  approvalReconnectTimer = null;
  approvalSocket?.close();
  approvalSocket = null;
  approvalReconnectAttempt = 0;
  connectApprovalSocket();
}

function connectApprovalSocket() {
  const generation = approvalConnectionGeneration;
  let socket;
  try {
    const url = new URL(approvalBaseUrl);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.pathname = '/ws';
    url.search = '';
    url.hash = '';
    socket = new WebSocket(url.href);
  } catch {
    scheduleApprovalReconnect(generation);
    return;
  }
  approvalSocket = socket;
  let heartbeatTimer = null;

  socket.onopen = () => {
    socket.send(JSON.stringify({ type: 'client.ready', client: 'chatgpt-extension' }));
    heartbeatTimer = setInterval(() => {
      if (socket.readyState !== WebSocket.OPEN) return;
      try { socket.send(JSON.stringify({ type: 'client.ping' })); } catch { socket.close(); }
    }, 20_000);
    approvalReconnectAttempt = 0;
    void resyncApprovalQueue();
  };

  socket.onmessage = ({ data }) => {
    if (approvalSocket !== socket) return;
    if (typeof data !== 'string') {
      socket.close();
      return;
    }
    let event;
    try { event = JSON.parse(data); } catch { socket.close(); return; }
    void handleApprovalEvent(event).catch(() => socket.close());
  };
  socket.onerror = () => socket.close();
  socket.onclose = () => {
    if (heartbeatTimer) clearInterval(heartbeatTimer);
    heartbeatTimer = null;
    if (approvalSocket === socket) {
      approvalSocket = null;
      clearApprovalQueue();
    }
    if (generation === approvalConnectionGeneration) scheduleApprovalReconnect(generation);
  };
}

function scheduleApprovalReconnect(generation) {
  if (generation !== approvalConnectionGeneration || approvalReconnectTimer) return;
  const delayMs = Math.min(30_000, 500 * (2 ** approvalReconnectAttempt++));
  approvalReconnectTimer = setTimeout(() => {
    approvalReconnectTimer = null;
    if (generation === approvalConnectionGeneration) connectApprovalSocket();
  }, delayMs);
}

async function handleApprovalEvent(event) {
  if (!event || typeof event !== 'object') return;
  if (event.type === 'system.resync_required' || event.type === 'system.connected') {
    await resyncApprovalQueue();
    return;
  }
  if (event.type === 'conversation.approval_pending' || event.type === 'approval.pending' || event.type === 'plan.question_pending') {
    await resyncApprovalQueue();
    return;
  }
  if (['conversation.approval_resolved', 'approval.resolved', 'plan.question_resolved'].includes(event.type)) {
    // Invalidate in-flight reads before fetching the remaining pending items.
    clearApprovalQueue();
    await resyncApprovalQueue();
  }
}

async function resyncApprovalQueue() {
  const revision = ++approvalRevision;
  try {
    const [conversations, activities, planQuestions] = await Promise.all([
      getJson(approvalBaseUrl, '/api/local/tasks/approvals/pending'),
      getJson(approvalBaseUrl, '/api/local/tasks/activity-approvals/pending'),
      getJson(approvalBaseUrl, '/api/local/plan/questions/pending'),
    ]);
    const next = new Map();
    for (const task of Array.isArray(conversations) ? conversations : []) {
      if (!task?.id || task.allowExecute !== null || task.status !== 'pending') continue;
      const item = {
        key: conversationApprovalKey(task.id),
        kind: 'conversation',
        taskId: task.id,
        title: task.title || task.id,
        deadlineUtc: task.approvalDeadlineUtc || null,
        createdAtUtc: task.createdAtUtc || null,
      };
      next.set(item.key, item);
    }
    for (const approval of Array.isArray(activities) ? activities : []) {
      if (!approval?.taskId || !approval?.activityId) continue;
      const item = {
        key: activityApprovalKey(approval.taskId, approval.activityId),
        kind: 'activity',
        taskId: approval.taskId,
        activityId: approval.activityId,
        turnId: approval.turnId || undefined,
        tool: approval.tool || 'tool',
        input: approval.input ?? null,
        deadlineUtc: approval.approvalDeadlineUtc || null,
        createdAtUtc: approval.createdAtUtc || null,
      };
      next.set(item.key, item);
    }
    for (const question of Array.isArray(planQuestions) ? planQuestions : []) {
      if (!question?.id || !question?.taskId || !Array.isArray(question.options) || question.options.length !== 2) continue;
      const item = {
        key: planQuestionKey(question.id),
        kind: 'plan',
        questionId: question.id,
        taskId: question.taskId,
        turnId: question.turnId || undefined,
        question: question.question || '',
        options: question.options,
        createdAtMs: Number(question.createdAtMs) || Date.now(),
        deadlineAtMs: Number(question.deadlineAtMs) || 0,
      };
      next.set(item.key, item);
    }
    if (revision !== approvalRevision) return;
    approvalItems.clear();
    for (const [key, item] of next) approvalItems.set(key, item);
    await broadcastApprovalState();
  } catch {
    if (revision === approvalRevision) clearApprovalQueue();
  }
}

function configureApprovalSound(enabled) {
  if (approvalSoundEnabled === (enabled !== false)) return;
  approvalSoundEnabled = enabled !== false;
  void broadcastApprovalState();
}

function configureApprovalLanguage(language) {
  approvalLanguage = language === 'vi' ? 'vi' : 'en';
  void broadcastApprovalState();
  void broadcastChatGptLanguage();
}

async function broadcastChatGptLanguage() {
  const tabs = await chatGptTabs();
  await Promise.all(tabs.filter((tab) => tab.id).map((tab) => sendToChatGpt(tab.id,
    { type: 'chatcmd-language-change', language: approvalLanguage }, { quiet: true }).catch(() => undefined)));
}

function unexpired(item) {
  const deadline = item.kind === 'plan' ? item.deadlineAtMs : Date.parse(item.deadlineUtc);
  return Number.isFinite(deadline) && deadline > Date.now();
}

async function approvalBridgeState(sender, requestId) {
  const tabId = sender?.tab?.id;
  const connected = approvalSocket?.readyState === WebSocket.OPEN;
  const state = { items: [], connected, soundEnabled: approvalSoundEnabled, language: approvalLanguage };
  if (!connected || !approvalItems.size || !tabId || sender.frameId !== 0 || !requestId
      || !isChatGptUrl(sender.url) || !isChatGptUrl(sender.tab.url)) return state;
  const revision = approvalRevision;
  const context = await requestContext(requestId);
  if (!context || context.tabId !== tabId || localOrigin(context.localBaseUrl) !== approvalBaseUrl) return state;
  const liveId = conversationIdFromUrl(sender.url);
  if (liveId !== conversationIdFromUrl(sender.tab.url)) return state;
  let taskId, turnId;
  let conversationId = context.conversationId || conversationIdFromUrl(context.conversationUrl);
  if (context.mode === 'subagent') {
    const key = SUBAGENT_PREFIX + context.subagentId;
    const binding = (await chrome.storage.session.get(key))[key];
    if (!context.childTaskId || binding?.requestId !== requestId || binding.tabId !== tabId
        || binding.attempt !== context.attempt) return state;
    taskId = context.childTaskId;
    if (![...approvalItems.values()].some(item => item.taskId === taskId && unexpired(item))) return state;
    const worker = await subagentHeartbeatState(context);
    if (!worker.active || worker.attempt !== context.attempt || !['pending', 'running'].includes(worker.status)) return state;
  } else {
    const request = await getJson(approvalBaseUrl, '/api/local/chatgpt/requests/' + encodeURIComponent(requestId));
    if (request?.id !== requestId || request.status !== 'running' || request.hasFinalResponse || !request.taskId) return state;
    taskId = request.taskId;
    turnId = request.turnId;
    conversationId = request.conversationId || conversationId;
  }
  if (conversationId && !isProvisionalConversationId(conversationId) && liveId !== conversationId) return state;
  const current = await requestContext(requestId);
  if (revision !== approvalRevision || approvalSocket?.readyState !== WebSocket.OPEN
      || current?.tabId !== tabId || current.localBaseUrl !== context.localBaseUrl
      || current.childTaskId !== context.childTaskId || current.attempt !== context.attempt) return state;
  state.items = sortedApprovalItems().filter(item => item.taskId === taskId && unexpired(item)
    && (!item.turnId || !turnId || item.turnId === turnId));
  return state;
}

async function resolveGlobalApproval(message, sender) {
  const { items } = await approvalBridgeState(sender, message.requestId);
  const item = items.find(candidate => candidate.key === message.item?.key);
  if (!item || item.taskId !== message.item.taskId || item.turnId !== message.item.turnId
      || approvalItems.get(item.key) !== item || !unexpired(item)) {
    throw new Error('Approval no longer belongs to this tab.');
  }
  const decision = message.decision;
  if (item.kind === 'conversation') {
    if (!['allow', 'reject'].includes(decision)) throw new Error('Quyết định phê duyệt đoạn trò chuyện không hợp lệ.');
    await postJson(approvalBaseUrl, `/api/local/tasks/${encodeURIComponent(item.taskId)}/${decision === 'allow' ? 'approve-execution' : 'reject-execution'}`, {});
    approvalItems.delete(conversationApprovalKey(item.taskId));
  } else if (item.kind === 'activity') {
    if (!item.activityId || !['allow', 'allowSimilar', 'reject'].includes(decision)) throw new Error('Quyết định phê duyệt lệnh không hợp lệ.');
    try {
      await postJson(approvalBaseUrl, `/api/local/tasks/${encodeURIComponent(item.taskId)}/activities/${encodeURIComponent(item.activityId)}/approval`, {
        turnId: item.turnId || undefined,
        decision,
        reason: typeof message.reason === 'string' && message.reason.trim() ? message.reason.trim() : undefined,
      });
    } catch (error) {
      if (!String(errorMessage(error)).toLowerCase().includes('no longer pending') && !String(errorMessage(error)).toLowerCase().includes('resolved')) throw error;
    }
    approvalItems.delete(activityApprovalKey(item.taskId, item.activityId));
  } else if (item.kind === 'plan') {
    if (!item.questionId) throw new Error('Thiếu question ID của Plan Mode.');
    let body;
    if (message.answerKind === 'option') {
      const optionIndex = Number(message.optionIndex);
      if (optionIndex !== 1 && optionIndex !== 2) throw new Error('Lựa chọn Plan Mode không hợp lệ.');
      body = { kind: 'option', optionIndex };
    } else if (message.answerKind === 'custom') {
      const text = String(message.answerText || '').trim();
      if (!text) throw new Error('Câu trả lời tùy chỉnh không được để trống.');
      body = { kind: 'custom', text };
    } else {
      throw new Error('Kiểu câu trả lời Plan Mode không hợp lệ.');
    }
    await postJson(approvalBaseUrl, `/api/local/plan/questions/${encodeURIComponent(item.questionId)}/answer`, body);
    approvalItems.delete(planQuestionKey(item.questionId));
  } else {
    throw new Error('Loại phê duyệt không được hỗ trợ.');
  }
  await broadcastApprovalState();
  return { resolved: true };
}

async function broadcastApprovalState() {
  // Notify without disclosing any approval data. Only a live controller can request its scope.
  const tabs = await chatGptTabs();
  await Promise.allSettled(tabs.filter(tab => tab.id).map(tab =>
    chrome.tabs.sendMessage(tab.id, { type: 'chatcmd-approval-refresh' })));
}

function sortedApprovalItems() {
  return [...approvalItems.values()].sort((left, right) => {
    const leftTime = left.kind === 'plan' ? Number(left.createdAtMs) || 0 : Date.parse(left.createdAtUtc || '') || 0;
    const rightTime = right.kind === 'plan' ? Number(right.createdAtMs) || 0 : Date.parse(right.createdAtUtc || '') || 0;
    return leftTime - rightTime || left.key.localeCompare(right.key);
  });
}

function conversationApprovalKey(taskId) { return `conversation:${taskId}`; }
function activityApprovalKey(taskId, activityId) { return `activity:${taskId}:${activityId}`; }
function planQuestionKey(questionId) { return `plan:${questionId}`; }

void startApprovalBridge();
