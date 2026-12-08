import { getAppLanguage } from '../i18n';
import type { SubagentRun } from '../types';

const labels = {
  disabled: ['0 (Disabled)', '0 (Tắt)'],
  policy: ['0 disables new child Agents. A value above 0 lets the model decide when delegation would improve a task, independent of language or keywords.', '0 tắt Agent con. Giá trị lớn hơn 0 cho phép model tự quyết định khi nào chia việc sẽ hữu ích, không phụ thuộc ngôn ngữ hoặc từ khóa.'],
  capacity: ['The limit is shared by the entire Agent tree. A nested Agent works locally when all slots are occupied. Values above 0 may create additional model sessions or ChatGPT conversations.', 'Giới hạn áp dụng cho toàn bộ cây Agent. Khi hết chỗ, Agent con xử lý tại chỗ thay vì gọi thêm Agent. Giá trị lớn hơn 0 có thể tạo thêm phiên model hoặc cuộc trò chuyện ChatGPT.'],
  header: ['Conversation header', 'Tiêu đề cuộc trò chuyện'],
  parent: ['Delegated by', 'Được giao bởi'],
  preview: ['Preview conversation', 'Xem trước cuộc trò chuyện'],
  previewError: ['Could not load conversation preview.', 'Không thể tải nội dung cuộc trò chuyện.'],
  goToConversation: ['Go to conversation', 'Tới đoạn trò chuyện'],
  requestedModel: ['Model hint', 'Gợi ý model'],
  effectiveModel: ['Effective model', 'Model thực tế'],
  dispatchRoute: ['Dispatch route', 'Tuyến dispatch'],
  outcome: ['Outcome', 'Kết quả'],
  unknown: ['Unknown', 'Chưa xác định'],
  routeSamplingTools: ['Sampling (tools)', 'Sampling (tools)'],
  routeSamplingText: ['Sampling (text)', 'Sampling (text)'],
  routeExtensionFallback: ['Browser extension fallback', 'Dự phòng bằng extension trình duyệt'],
  routeExisting: ['Existing child', 'Agent con đã tồn tại'],
  routeUnknown: ['Unknown', 'Chưa xác định'],
  outcomeCompleted: ['Completed', 'Hoàn tất'],
  outcomePartial: ['Partially completed', 'Hoàn thành một phần'],
  outcomeBlocked: ['Blocked', 'Bị chặn'],
  outcomeFailed: ['Failed', 'Thất bại'],
  outcomeRunning: ['Running', 'Đang chạy'],
  outcomePending: ['Waiting to start', 'Đang chờ bắt đầu'],
  outcomeStopped: ['Stopped', 'Đã dừng'],
  outcomeTimedOut: ['Timed out', 'Quá thời gian'],
  outcomeInterrupted: ['Interrupted', 'Bị gián đoạn'],
  outcomeUnknown: ['Unknown', 'Chưa xác định'],
} as const;
export function subagentLabel(key: keyof typeof labels) {
  return labels[key][getAppLanguage() === 'vi' ? 1 : 0];
}

export type SubagentDispatchRoute = 'samplingTools' | 'samplingText' | 'extensionFallback' | 'existing' | 'unknown';
export type SubagentOutcome = 'completed' | 'partial' | 'blocked' | 'failed' | 'running' | 'pending' | 'stopped' | 'timedOut' | 'interrupted' | 'unknown';
export interface SubagentDispatchFacts { requestedModel: string | null; dispatchRoute: SubagentDispatchRoute; effectiveModel: string | null; effectiveModelVerified: boolean; outcome: SubagentOutcome }
const routeLabelKeys: Record<SubagentDispatchRoute, keyof typeof labels> = { samplingTools: 'routeSamplingTools', samplingText: 'routeSamplingText', extensionFallback: 'routeExtensionFallback', existing: 'routeExisting', unknown: 'routeUnknown' };
const outcomeLabelKeys: Record<SubagentOutcome, keyof typeof labels> = { completed: 'outcomeCompleted', partial: 'outcomePartial', blocked: 'outcomeBlocked', failed: 'outcomeFailed', running: 'outcomeRunning', pending: 'outcomePending', stopped: 'outcomeStopped', timedOut: 'outcomeTimedOut', interrupted: 'outcomeInterrupted', unknown: 'outcomeUnknown' };
const outcomeAliases = new Map<string, SubagentOutcome>([['completed', 'completed'], ['done', 'completed'], ['partial', 'partial'], ['blocked', 'blocked'], ['failed', 'failed'], ['running', 'running'], ['pending', 'pending'], ['stopped', 'stopped'], ['timedout', 'timedOut'], ['timeout', 'timedOut'], ['interrupted', 'interrupted']]);
function trimmedModel(value?: string | null) { const trimmed = value?.trim(); return trimmed ? trimmed : null; }

// Requested/picker labels are never promoted to the effective model; only a verified
// sampling host report counts, and browser children stay unknown. Lifecycle status
// (including `completed`) is never a work outcome: only explicit outcome fields count.
export function subagentDispatchFacts(agent: Pick<SubagentRun, 'requestedModel' | 'effectiveModel' | 'effectiveModelVerified' | 'dispatchRoute' | 'dispatchMode' | 'status' | 'outcome' | 'workOutcome' | 'workOutcomeProvenance'>): SubagentDispatchFacts {
  const routeValue = trimmedModel(agent.dispatchRoute) ?? trimmedModel(agent.dispatchMode);
  const dispatchRoutes = new Set<string>(['samplingTools', 'samplingText', 'extensionFallback', 'existing', 'unknown']);
  const dispatchRoute: SubagentDispatchRoute = routeValue && dispatchRoutes.has(routeValue) ? routeValue as SubagentDispatchRoute : 'unknown';
  const effectiveModel = agent.effectiveModelVerified === true && dispatchRoute.startsWith('sampling') ? trimmedModel(agent.effectiveModel) : null;
  const explicitOutcome = (trimmedModel(agent.outcome) ?? trimmedModel(agent.workOutcome))?.toLowerCase();
  const legacyCompleted = explicitOutcome === 'completed' && agent.workOutcomeProvenance != null && agent.workOutcomeProvenance !== 'agentDeclared';
  const outcomeValue = legacyCompleted ? 'unknown' : explicitOutcome;
  return { requestedModel: trimmedModel(agent.requestedModel), dispatchRoute, effectiveModel, effectiveModelVerified: effectiveModel !== null, outcome: outcomeValue ? outcomeAliases.get(outcomeValue) ?? 'unknown' : 'unknown' };
}
export function subagentRouteLabel(route: SubagentDispatchRoute) { return subagentLabel(routeLabelKeys[route]); }
export function subagentOutcomeLabel(outcome: SubagentOutcome) { return subagentLabel(outcomeLabelKeys[outcome]); }
export function subagentFactRows(agent: Pick<SubagentRun, 'requestedModel' | 'effectiveModel' | 'effectiveModelVerified' | 'dispatchRoute' | 'dispatchMode' | 'status' | 'outcome' | 'workOutcome' | 'workOutcomeProvenance'>): { key: 'requestedModel' | 'dispatchRoute' | 'effectiveModel' | 'outcome'; label: string; value: string }[] {
  const facts = subagentDispatchFacts(agent);
  return [
    { key: 'requestedModel', label: subagentLabel('requestedModel'), value: facts.requestedModel ?? subagentLabel('unknown') },
    { key: 'dispatchRoute', label: subagentLabel('dispatchRoute'), value: subagentRouteLabel(facts.dispatchRoute) },
    { key: 'effectiveModel', label: subagentLabel('effectiveModel'), value: facts.effectiveModel ?? subagentLabel('unknown') },
    { key: 'outcome', label: subagentLabel('outcome'), value: subagentOutcomeLabel(facts.outcome) },
  ];
}

/** Stable pre-order, preserving orphaned/legacy entries rather than silently hiding them. */
export function subagentTreeRows(agents: SubagentRun[]): { agent: SubagentRun; depth: number }[] {
  const byTask = new Set(agents.flatMap((agent) => agent.taskId ? [agent.taskId] : []));
  const children = new Map<string, SubagentRun[]>();
  for (const agent of agents) {
    if (!agent.parentTaskId) continue;
    const siblings = children.get(agent.parentTaskId) ?? [];
    siblings.push(agent);
    children.set(agent.parentTaskId, siblings);
  }
  const rows: { agent: SubagentRun; depth: number }[] = [];
  const visited = new Set<string>();
  function visit(agent: SubagentRun, depth: number) {
    if (visited.has(agent.id)) return;
    visited.add(agent.id);
    rows.push({ agent, depth });
    for (const child of agent.taskId ? children.get(agent.taskId) ?? [] : []) visit(child, depth + 1);
  }
  for (const agent of agents) if (!agent.parentTaskId || !byTask.has(agent.parentTaskId)) visit(agent, 0);
  for (const agent of agents) visit(agent, 0);
  return rows;
}
