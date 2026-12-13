import { tr } from './i18n';
import type { CompactHistory, CompactJob } from './chatgpt/compact/types';
import type { UpdateStatus } from './updates/types';
import type { Agent, AgentInput, ChatGptBridge, ChatGptQueuedMessage, ChatGptRequest, CommandExecutionMode, LiveTerminalOutput, LocalSettings, McpStatus, Overview, PlanQuestion, PlanQuestionAnswer, PluginLink, ProblemDetails, SecretResult, Session, SessionDetail, Skill, SkillInstallPreview, SkillInstallResult, SkillOptionValue, Task, TaskActivityDetail, TaskDetail, TaskPage, Tool, ToolPreset, Tunnel, TunnelTestResult, UserSkill, WorkspaceProject } from './types';

export class ApiError extends Error {
  constructor(message: string, public status?: number, public problem?: ProblemDetails) { super(message); this.name = 'ApiError'; }
}

export interface ElevationStatus { supported: boolean; elevated: boolean }
export interface AuthStatus { configured: boolean; authenticated: boolean; idleTimeoutSeconds: number }
export interface DatabaseDiagnostics { path: string; tableCount: number; totalRows: number; fileSizeBytes: number; pageCount: number; pageSizeBytes: number; freePageCount: number; usedSizeBytes: number; tables: Array<{ name: string; rowCount: number }> }
export interface DiagnosticLogs { path: string; lineCount: number; lines: string[] }
export interface ToolMetricView {
  tool: string;
  class: string;
  status: string;
  calls: number;
  durationMs: number;
  maxDurationMs: number;
  queueWaitMs: number;
  filesScanned: number;
  entriesScanned: number;
  bytesRead: number;
  bytesWritten: number;
  outputBytes: number;
  progressEvents: number;
  retries: number;
  truncations: number;
  artifactExternalizations: number;
}
export interface ActiveToolOperation {
  operationId: string;
  tool: string;
  class: string;
  phase: string;
  elapsedMs: number;
  requestCorrelation: string;
  taskCorrelation?: string | null;
  turnCorrelation?: string | null;
  sessionCorrelation?: string | null;
}
export type HealthStatus = 'Healthy' | 'Degraded' | 'Unavailable' | 'Not Configured' | 'Unknown';
export interface DiagnosticsHealth {
  checkedAtMs: number; version: string; platform: string; sqliteVersion: string | null;
  schemaVersion: number | null; expectedSchema: number; catalogCount: number | null;
  activeTasks: number | null; pendingSubagents: number | null; failedSubagents: number | null;
  finalizerFailures: number | null; dropped: number; checks: Record<string,HealthStatus>;
}
export interface RunStage {
  atMs: number; stage: string; requestId?: string; tool?: string; category?: string;
  errorCode?: string; turnId?: string; tabId?: number;
}
export interface DiagnosticRun {
  connectedAppConfigured?: boolean | null;
  subagentId: string; parentTaskId: string; parentTurnId: string; childTaskId: string | null;
  workerId: string | null; executionMode: string | null; status: string; attempt: number;
  events: RunStage[]; truncated: boolean;
}
export interface RunPage { items: DiagnosticRun[]; total: number; page: number; pageSize: number }

export interface TelemetrySummaryTotals { calls: number; success: number; failure: number; timeout: number; cancelled: number; averageDurationMs: number; maxDurationMs: number; errorRate: number }
export interface TelemetryToolSummary { medianMs?: number | null; errorCategory?: string | null; tool: string; calls: number; success: number; failure: number; timeout: number; cancelled: number; averageDurationMs: number; maxDurationMs: number; p50Ms: number | null; p95Ms: number | null; samples: number }
export interface TelemetryDailyPoint { date: string; calls: number; success: number; failure: number; timeout: number; cancelled: number; averageDurationMs: number }
export interface TelemetryCountBucket { key: string; count: number }
export interface TelemetrySummary {
  fromMs: number; toMs: number; from: string; to: string;
  totals: TelemetrySummaryTotals;
  tools: TelemetryToolSummary[];
  daily: TelemetryDailyPoint[];
  diagnostics: { total: number; bySeverity: TelemetryCountBucket[]; byCategory: TelemetryCountBucket[] };
}
export interface TelemetryEvent {
  eventId: string; occurredAtMs: number; occurredAt: string; kind: string; severity: string;
  component: string; operation: string; toolName?: string | null; category?: string | null;
  errorCode?: string | null; outcome: string; durationMs?: number | null; taskId?: string | null;
  turnId?: string | null; requestId?: string | null; agentId?: string | null;
  executionRoute?: string | null; retryable?: boolean | null; origin: string;
  message?: string | null; details?: unknown; provenance: string;
}
export interface TelemetryEventsPage {
  items: TelemetryEvent[]; total: number; page: number; pageSize: number;
  fromMs: number; toMs: number; from: string; to: string; droppedByQueue: number;
}
export interface TelemetryEventQuery {
  fromMs: number; toMs: number; severity?: string; component?: string; category?: string;
  tool?: string; taskId?: string; q?: string; page?: number; pageSize?: number;
}
export interface ToolTelemetrySnapshot {
  enabled: boolean;
  activeOperations: ActiveToolOperation[];
  activeOperationsTotal: number;
  activeOperationsOmitted: number;
  metrics: ToolMetricView[];
  progressEvents: { emitted: number; coalesced: number; dropped: number };
  eventProjection: { receivedBytes: number; persistedBytes: number; realtimeBytes: number; externalizedBytes: number; redactions: number; truncatedEvents: number; externalizationFailures: number };
  artifactBytes: number;
  blobBytes: number;
  operationJournalActive: number;
  subagentLeaseExpired: { heartbeat: number; hardDeadline: number; workerRestart: number };
  historySize: number;
  historyLimit: number;
}
export interface SubagentFallbackRequest {
  unclaimedDispatch?: boolean;
  agentName?: string | null;
  connectedAppId?: string | null;
  subagentId: string;
  parentTaskId?: string;
  parentTurnId?: string;
  childTaskId: string;
  name: string;
  projectFolder?: string | null;
  submittedContent: string;
  attempt: number;
  maxAttempts: number;
  conversationId?: string | null;
  conversationUrl?: string | null;
}

export interface SubagentFallbackResult {
  accepted: boolean;
  completed?: boolean;
  retryScheduled?: boolean;
  exhausted?: boolean;
  attempt?: number;
  maxAttempts?: number;
  reason?: string;
}

async function rawRequest(path: string, init: RequestInit = {}): Promise<Response> {
  const headers = new Headers(init.headers);
  headers.set('X-ChatCmdClient', 'local-ui');
  if (typeof init.body === 'string' && !headers.has('Content-Type')) headers.set('Content-Type', 'application/json');
  let response: Response;
  try { response = await fetch(path, { ...init, headers }); }
  catch { throw new ApiError(tr('Local API is unavailable. Check that ChatCMD is running.')); }
  if (!response.ok) {
    if (response.status === 401) window.dispatchEvent(new Event('chatcmd-auth-required'));
    let problem: ProblemDetails | undefined;
    try { problem = await response.clone().json() as ProblemDetails; }
    catch { /* binary or malformed error response */ }
    const fieldErrors = problem?.errors ? Object.values(problem.errors).flat().join(' ') : '';
    throw new ApiError(fieldErrors || problem?.message || problem?.detail || problem?.title || tr('Request failed ({status})', { status: response.status }), response.status, problem);
  }
  return response;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await rawRequest(path, init);
  if (response.status === 204) return undefined as T;
  let payload: T | ProblemDetails | undefined;
  try { payload = await response.json() as T | ProblemDetails; }
  catch { /* malformed success response */ }
  if (payload === undefined) throw new ApiError(tr('Request failed ({status})', { status: response.status }), response.status);
  return payload as T;
}
const json = (value: unknown) => JSON.stringify(value);
const item = (value: string) => encodeURIComponent(value);

export const api = {
  chatGptCompact: (taskId: string) => request<CompactHistory>(`/api/local/tasks/${item(taskId)}/chatgpt/compact`),
  startChatGptCompact: (taskId: string, continueAfterCompact = false) => request<CompactJob>(`/api/local/tasks/${item(taskId)}/chatgpt/compact`, { method: 'POST', body: json({ continueAfterCompact }) }),
  chatGptCompactJob: (jobId: string) => request<CompactJob>(`/api/local/chatgpt/compact/${item(jobId)}`),
  cancelChatGptCompact: (jobId: string, expectedRevision: number) => request<CompactJob>(`/api/local/chatgpt/compact/${item(jobId)}/checkpoint`, { method: 'POST', body: json({ expectedRevision, phase: 'cancelled' }) }),
  authStatus: () => request<AuthStatus>('/api/local/auth/status'),
  setupAuth: (password: string, confirmPassword: string) => request<{ authenticated: boolean }>('/api/local/auth/setup', { method: 'POST', body: json({ password, confirmPassword }) }),
  login: (password: string) => request<{ authenticated: boolean }>('/api/local/auth/login', { method: 'POST', body: json({ password }) }),
  logout: () => request<{ authenticated: boolean }>('/api/local/auth/logout', { method: 'POST', body: '{}' }),
  changePassword: (currentPassword: string, newPassword: string, confirmPassword: string) => request<{ authenticated: boolean }>('/api/local/auth/change-password', { method: 'POST', body: json({ currentPassword, newPassword, confirmPassword }) }),
  overview: () => request<Overview>('/api/local/overview'),
  mcpStatus: () => request<McpStatus>('/api/local/mcp/status'),
  agents: () => request<Agent[]>('/api/local/mcp/agents'),
  agent: (id: string) => request<Agent>(`/api/local/mcp/agents/${item(id)}`),
  createAgent: (input: AgentInput) => request<SecretResult>('/api/local/mcp/agents', { method: 'POST', body: json(input) }),
  updateAgent: (id: string, input: AgentInput) => request<Agent>(`/api/local/mcp/agents/${item(id)}`, { method: 'PUT', body: json(input) }),
  deleteAgent: (id: string) => request<void>(`/api/local/mcp/agents/${item(id)}`, { method: 'DELETE' }),
  rotateAgentSecret: (id: string) => request<SecretResult>(`/api/local/mcp/agents/${item(id)}/rotate-secret`, { method: 'POST' }),
  setAgentEnabled: (id: string, enabled: boolean) => request<Agent>(`/api/local/mcp/agents/${item(id)}/enabled`, { method: 'PATCH', body: json({ enabled }) }),
  tunnels: () => request<Tunnel[]>('/api/local/mcp/tunnels'),
  createTunnel: (baseUrl: string) => request<Tunnel>('/api/local/mcp/tunnels', { method: 'POST', body: json({ baseUrl }) }),
  deleteTunnel: (id: number) => request<{ deleted: boolean; id: number }>(`/api/local/mcp/tunnels/${id}`, { method: 'DELETE' }),
  testTunnel: (id: number) => request<TunnelTestResult>(`/api/local/mcp/tunnels/${id}/test`, { method: 'POST', body: '{}' }),
  pluginLinks: (agentId: string) => request<PluginLink[]>(`/api/local/mcp/agents/${item(agentId)}/plugin-links`),
  copyPluginLink: (agentId: string, tunnelId: number) => request<{ endpoint: string }>(`/api/local/mcp/agents/${item(agentId)}/plugin-links/${tunnelId}`, { method: 'POST', body: '{}' }),
  tools: () => request<Tool[]>('/api/local/mcp/tools'),
  presets: () => request<ToolPreset[]>('/api/local/mcp/tool-presets'),
  pickProjectFolder: () => request<{ path: string | null }>('/api/local/system/folder-picker', { method: 'POST', body: '{}' }),
  pickFilePath: () => request<{ path: string | null }>('/api/local/system/file-picker', { method: 'POST', body: '{}' }),
  openChatGptExtensionFolder: () => request<{ opened: boolean; target: string }>('/api/local/system/chatgpt-extension-folder/open', { method: 'POST', body: '{}' }),
  openBrowserExtensions: (browser: 'chrome' | 'edge' | 'brave') => request<{ opened: boolean; target: string }>('/api/local/system/browser-extensions/open', { method: 'POST', body: json({ browser }) }),
  elevationStatus: () => request<ElevationStatus>('/api/local/system/elevation'),
  restartElevated: () => request<ElevationStatus>('/api/local/system/elevation/restart', { method: 'POST', body: '{}' }),
  exitApplication: () => request<{ closing: boolean }>('/api/local/system/exit', { method: 'POST', body: '{}' }),
  workspaceProjects: () => request<WorkspaceProject[]>('/api/local/workspaces/projects'),
  saveWorkspaceProject: (input: { name: string; path: string; chatGptProjectUrl?: string }) => request<WorkspaceProject>('/api/local/workspaces/projects', { method: 'POST', body: json(input) }),
  updateWorkspaceProject: (id: string, input: { name: string; path: string; chatGptProjectUrl?: string }) => request<WorkspaceProject>(`/api/local/workspaces/projects/${item(id)}`, { method: 'PUT', body: json(input) }),
  deleteWorkspaceProject: (id: string) => request<{ deleted: boolean; deletedConversations: number; preservedConversations: number }>(`/api/local/workspaces/projects/${item(id)}`, { method: 'DELETE' }),
  reorderWorkspaceProjects: (projectIds: string[]) => request<void>('/api/local/workspaces/projects/order', { method: 'PUT', body: json({ projectIds }) }),
  createChatGptRequest: (input: { agentId: string; model?: string; projectFolder?: string; content: string }) => request<ChatGptRequest>('/api/local/chatgpt/requests', { method: 'POST', body: json(input) }),
  chatGptRequest: (id: string) => request<ChatGptRequest>(`/api/local/chatgpt/requests/${item(id)}`),
  chatGptBridge: (taskId: string) => request<ChatGptBridge>(`/api/local/chatgpt/tasks/${item(taskId)}`),
  sendChatGptMessage: (taskId: string, input: { model?: string; projectFolder?: string; content: string }) => request<ChatGptRequest>(`/api/local/chatgpt/tasks/${item(taskId)}/messages`, { method: 'POST', body: json(input) }),
  stopChatGptMessage: (taskId: string) => request<ChatGptRequest>(`/api/local/chatgpt/tasks/${item(taskId)}/stop`, { method: 'POST', body: '{}' }),
  chatGptQueue: (taskId: string) => request<ChatGptQueuedMessage[]>(`/api/local/chatgpt/tasks/${item(taskId)}/queue`),
  createChatGptQueuedMessage: (taskId: string, input: { content: string; mode: 'queued' | 'immediate' }) => request<ChatGptQueuedMessage>(`/api/local/chatgpt/tasks/${item(taskId)}/queue`, { method: 'POST', body: json(input) }),
  updateChatGptQueuedMessage: (taskId: string, messageId: string, input: { content?: string; mode?: 'queued' | 'immediate' }) => request<ChatGptQueuedMessage>(`/api/local/chatgpt/tasks/${item(taskId)}/queue/${item(messageId)}`, { method: 'PATCH', body: json(input) }),
  deleteChatGptQueuedMessage: (taskId: string, messageId: string) => request<void>(`/api/local/chatgpt/tasks/${item(taskId)}/queue/${item(messageId)}`, { method: 'DELETE' }),
  reorderChatGptQueue: (taskId: string, messageIds: string[]) => request<void>(`/api/local/chatgpt/tasks/${item(taskId)}/queue/order`, { method: 'PUT', body: json({ messageIds }) }),
  tasks: (cursor?: string, limit = 10, projectFolder?: string) => request<TaskPage>(`/api/local/tasks?limit=${limit}${cursor ? `&cursor=${item(cursor)}` : ''}${projectFolder ? `&projectFolder=${item(projectFolder)}` : ''}`),
  pendingConversationApprovals: () => request<Task[]>('/api/local/tasks/approvals/pending'),
  pendingSubagentFallbacks: () => request<SubagentFallbackRequest[]>('/api/local/subagents/fallback/pending'),
  reportSubagentFallbackResult: (id: string, input: { attempt: number; status: 'failed' | 'stopped' | 'completed'; errorMessage?: string; assistantContent?: string; conversationId?: string; conversationUrl?: string }) => request<SubagentFallbackResult>(`/api/local/subagents/${item(id)}/fallback/result`, { method: 'POST', body: json(input) }),
  pendingPlanQuestions: () => request<PlanQuestion[]>('/api/local/plan/questions/pending'),
  answerPlanQuestion: (question: PlanQuestion, answer: PlanQuestionAnswer) => request<{ accepted: boolean; questionId: string; taskId: string; turnId: string; questionKind: PlanQuestion['questionKind'] }>(`/api/local/plan/questions/${item(question.id)}/answer`, { method: 'POST', body: json({ ...answer, taskId: question.taskId, turnId: question.turnId }) }),
  task: (id: string, cursor?: string, limit = 2) => request<TaskDetail>(`/api/local/tasks/${item(id)}?limit=${limit}${cursor ? `&cursor=${item(cursor)}` : ''}`),
  taskActivity: (taskId: string, activityId: string) => request<TaskActivityDetail>(`/api/local/tasks/${item(taskId)}/activities/${item(activityId)}`),
  setTaskTitle: (id: string, title: string) => request<TaskDetail>(`/api/local/tasks/${item(id)}/title`, { method: 'PUT', body: json({ title }) }),
  deleteTask: (id: string) => request<void>(`/api/local/tasks/${item(id)}`, { method: 'DELETE' }),
  taskAction: (id: string, action: string, body?: unknown) => request<TaskDetail>(`/api/local/tasks/${item(id)}/${action}`, { method: 'POST', body: body === undefined ? undefined : json(body) }),
  stopTask: (id: string) => request<TaskDetail>(`/api/local/tasks/${item(id)}/stop`, { method: 'POST', body: '{}' }),
  taskExecutionMode: (id: string, signal?: AbortSignal) => request<{ mode: CommandExecutionMode; overridden: boolean }>(`/api/local/tasks/${item(id)}/command-execution-mode`, { signal }),
  setTaskExecutionMode: (id: string, mode: CommandExecutionMode) => request<{ mode: CommandExecutionMode; overridden: boolean }>(`/api/local/tasks/${item(id)}/command-execution-mode`, { method: 'PUT', body: json({ mode }) }),
  stopTaskActivity: (taskId: string, activityId: string, input: { turnId?: string; reason?: string }) => request<void>(`/api/local/tasks/${item(taskId)}/activities/${item(activityId)}/stop`, { method: 'POST', body: json(input) }),
  resolveTaskApproval: (taskId: string, activityId: string, input: { turnId?: string; decision: 'allow' | 'allowSimilar' | 'reject'; reason?: string }) => request<{ accepted: boolean; decision: string }>(`/api/local/tasks/${item(taskId)}/activities/${item(activityId)}/approval`, { method: 'POST', body: json(input) }),
  revokeTaskApprovalGrant: (taskId: string, grantId: string) => request<void>(`/api/local/tasks/${item(taskId)}/approval-grants/${item(grantId)}/revoke`, { method: 'POST' }),
  sessions: () => request<Session[]>('/api/local/sessions'),
  liveTerminals: () => request<Session[]>('/api/local/sessions/terminals/live'),
  liveTerminalOutput: (id: string, afterSequence = 0, waitMs = 20_000) => request<LiveTerminalOutput>(`/api/local/sessions/${item(id)}/live?afterSequence=${afterSequence}&waitMs=${waitMs}`),
  writeTerminalInput: (id: string, text: string) => request<{ accepted: boolean; writtenBytes: number }>(`/api/local/sessions/${item(id)}/input`, { method: 'POST', body: json({ text }) }),
  resizeTerminal: (id: string, columns: number, rows: number) => request<{ accepted: boolean; columns: number; rows: number }>(`/api/local/sessions/${item(id)}/resize`, { method: 'POST', body: json({ columns, rows }) }),
  session: (id: string, cursor?: string) => request<SessionDetail>(`/api/local/sessions/${item(id)}${cursor ? `?cursor=${item(cursor)}` : ''}`),
  sessionAction: (id: string, action: string, body?: unknown) => request<SessionDetail>(`/api/local/sessions/${item(id)}/${action}`, { method: 'POST', body: body === undefined ? undefined : json(body) }),
  skills: () => request<UserSkill[]>('/api/local/skills'),
  skill: (id: string) => request<Skill>(`/api/local/skills/${item(id)}`),
  setSkillEnabled: (id: string, isEnabled: boolean) => request<UserSkill>(`/api/local/skills/${item(id)}/enabled`, { method: 'PATCH', body: json({ isEnabled }) }),
  updateSkillOptions: (id: string, options: Record<string, SkillOptionValue>) => request<UserSkill>(`/api/local/skills/${item(id)}/options`, { method: 'PATCH', body: json({ options }) }),
  previewSkills: (repositoryUrl: string) => request<SkillInstallPreview>('/api/local/skills/preview', { method: 'POST', body: json({ repositoryUrl }) }),
  installSkills: (repositoryUrl: string, skillPaths: string[]) => request<SkillInstallResult>('/api/local/skills/install', { method: 'POST', body: json({ repositoryUrl, skillPaths }) }),
  deleteSkill: (id: string) => request<void>(`/api/local/skills/${item(id)}`, { method: 'DELETE' }),
  settings: () => request<LocalSettings>('/api/local/settings'),
  saveSettings: (value: LocalSettings) => request<LocalSettings>('/api/local/settings', { method: 'PUT', body: json(value) }),
  uploadInterfaceFont: (file: File, family: string) => request<{ family: string; fileName: string; mimeType: string; size: number }>('/api/local/settings/interface-font', { method: 'POST', headers: { 'Content-Type': file.type || 'application/octet-stream', 'X-ChatCmd-Font-Filename': file.name, 'X-ChatCmd-Font-Family': family }, body: file }),
  interfaceFontBlob: async () => (await rawRequest('/api/local/settings/interface-font')).blob(),
  deleteInterfaceFont: () => request<void>('/api/local/settings/interface-font', { method: 'DELETE' }),
  updateStatus: () => request<UpdateStatus>('/api/local/updates/status'),
  checkForUpdate: () => request<UpdateStatus>('/api/local/updates/check', { method: 'POST', body: '{}' }),
  startUpdate: () => request<UpdateStatus>('/api/local/updates/start', { method: 'POST', body: '{}' }),
  restartForUpdate: () => request<UpdateStatus>('/api/local/updates/restart', { method: 'POST', body: '{}' }),
  databaseDiagnostics: () => request<DatabaseDiagnostics>('/api/local/diagnostics/database'),
  diagnosticLogs: () => request<DiagnosticLogs>('/api/local/diagnostics/logs'),
  toolDiagnostics: () => request<ToolTelemetrySnapshot>('/api/local/diagnostics/tools'),
  diagnosticsHealth: (fromMs: number, toMs: number, signal?: AbortSignal) =>
    request<DiagnosticsHealth>(`/api/local/telemetry/health?fromMs=${fromMs}&toMs=${toMs}`, { signal }),
  diagnosticsTimeline: (query: Record<string,string>, signal?: AbortSignal) =>
    request<RunPage>(`/api/local/telemetry/timeline?${new URLSearchParams(query)}`, { signal }),
  telemetrySummary: (fromMs: number, toMs: number, signal?: AbortSignal) => request<TelemetrySummary>(`/api/local/telemetry/summary?${new URLSearchParams({ fromMs: String(fromMs), toMs: String(toMs) })}`, {signal}),
  telemetryEvents: (query: TelemetryEventQuery, signal?: AbortSignal) => {
    const params = new URLSearchParams({ fromMs: String(query.fromMs), toMs: String(query.toMs) });
    for (const [key, value] of Object.entries(query)) {
      if (key === 'fromMs' || key === 'toMs' || value === undefined || value === '') continue;
      params.set(key, String(value));
    }
    return request<TelemetryEventsPage>(`/api/local/telemetry/events?${params}`, {signal});
  },
  deleteAllUserData: () => request<void>('/api/local/diagnostics/user-data', { method: 'DELETE' }),
};
