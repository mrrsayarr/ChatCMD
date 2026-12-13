import { useCallback, useEffect, useRef } from 'react';
import { api, type SubagentFallbackRequest } from '../api';
import { chatGptExtensionAvailable, closeSubagentFallbackTab, dispatchSubagentFallback } from '../chatgptBridge';
import { useRealtime } from '../realtime';
import type { TimelineEvent } from '../types';
import { canonicalProjectPath } from './workspaceProjects';
import { ChatGptBridgeTimeoutError } from '../chatgpt/bridgeErrors';

export function GlobalSubagentFallbackBridge() {
  const inFlight = useRef(new Set<string>());

  const dispatchFallback = useCallback(async (fallback: SubagentFallbackRequest) => {
    if (!isDispatchable(fallback)) return;
    const key = `${fallback.subagentId}:${fallback.attempt}`;
    if (inFlight.current.has(key)) return;
    inFlight.current.add(key);
    try {
      let newConversationUrl: string | undefined;
      if (!fallback.conversationUrl && fallback.projectFolder) {
        const projects = await api.workspaceProjects();
        newConversationUrl = projects.find(
          (project) => canonicalProjectPath(project.path) === canonicalProjectPath(fallback.projectFolder ?? ''),
        )?.chatGptProjectUrl?.trim() || undefined;
      }
      await dispatchSubagentFallback({
        subagentId: fallback.subagentId,
        childTaskId: fallback.childTaskId,
        connectedApp: fallback.agentName?.trim(),
        connectedAppId: fallback.connectedAppId ?? undefined,
        submittedContent: fallback.submittedContent,
        attempt: fallback.attempt,
        conversationUrl: fallback.conversationUrl ?? undefined,
        newConversationUrl,
      });
    } catch (error) {
      if (error instanceof ChatGptBridgeTimeoutError) {
        // Dispatch may already be running. An absent ACK is not a negative ACK.
        // Keep the same attempt for reconciliation; server leases still bound its lifetime.
        console.warn('[ChatCMD] Subagent dispatch acknowledgement missing', {
          subagentId: fallback.subagentId, attempt: fallback.attempt, code: error.code,
        });
        return;
      }
      try {
        await api.reportSubagentFallbackResult(fallback.subagentId, {
          attempt: fallback.attempt,
          status: 'failed',
          errorMessage: error instanceof Error ? error.message : String(error),
        });
      } catch {
        // The pending endpoint will recover this attempt after the local API/realtime reconnects.
      }
    } finally {
      inFlight.current.delete(key);
    }
  }, []);

  const recoverPending = useCallback(async (freshOnly = false) => {
    try {
      const pending = await api.pendingSubagentFallbacks();
      const resumable = pending.filter((fallback) => fallback.unclaimedDispatch === true
        || (!freshOnly && Boolean(fallback.conversationUrl?.trim())));
      if (!resumable.length || !await chatGptExtensionAvailable()) return;
      await Promise.all(resumable.map(dispatchFallback));
    } catch {
      // A later realtime reconnect will try recovery again.
    }
  }, [dispatchFallback]);

  const realtimeState = useRealtime(useCallback((event: TimelineEvent) => {
    const payload = record(event.payload);
    if (event.type === 'subagent.fallback_requested') {
      const fallback = fallbackFromPayload(payload);
      if (fallback) void dispatchFallback(fallback);
      return;
    }
    // Claim means work has started, not finished. Closing here used to kill live children.
    // Completed children close themselves only after the browser captures the final answer.
    if (event.type === 'subagent.status' && ['failed', 'stopped', 'timedOut', 'interrupted'].includes(stringValue(payload.status))) {
      const subagentId = stringValue(payload.subagentId);
      if (subagentId) void closeSubagentFallbackTab(subagentId).catch(() => undefined);
    }
  }, [dispatchFallback]));

  useEffect(() => {
    if (realtimeState !== 'online') return;
    void recoverPending();
    // An extension can reconnect without changing the WebSocket state.
    const onFocus = () => void recoverPending(true);
    window.addEventListener('focus', onFocus);
    const timer = window.setInterval(onFocus, 15_000);
    return () => {
      window.removeEventListener('focus', onFocus);
      window.clearInterval(timer);
    };
  }, [realtimeState, recoverPending]);

  return null;
}

function fallbackFromPayload(payload: Record<string, unknown>): SubagentFallbackRequest | null {
  const subagentId = stringValue(payload.subagentId);
  const childTaskId = stringValue(payload.childTaskId);
  const submittedContent = stringValue(payload.submittedContent);
  const attempt = positiveInteger(payload.attempt);
  if (!subagentId || !childTaskId || !submittedContent || !attempt) return null;
  return {
    subagentId,
    childTaskId,
    agentName: stringValue(payload.agentName),
    connectedAppId: stringValue(payload.connectedAppId),
    submittedContent,
    attempt,
    maxAttempts: positiveInteger(payload.maxAttempts) ?? 3,
    parentTaskId: stringValue(payload.parentTaskId) || undefined,
    parentTurnId: stringValue(payload.parentTurnId) || undefined,
    name: stringValue(payload.name) || 'Sub-agent',
    projectFolder: stringValue(payload.projectFolder) || undefined,
    conversationId: stringValue(payload.conversationId) || undefined,
    conversationUrl: stringValue(payload.conversationUrl) || undefined,
  };
}

function isDispatchable(value: SubagentFallbackRequest) {
  return Boolean(
    value.subagentId.trim()
      && value.childTaskId.trim()
      && value.submittedContent.trim()
      && Number.isInteger(value.attempt)
      && value.attempt > 0,
  );
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : {};
}

function stringValue(value: unknown) {
  return typeof value === 'string' ? value.trim() : '';
}

function positiveInteger(value: unknown) {
  const number = Number(value);
  return Number.isInteger(number) && number > 0 ? number : null;
}
