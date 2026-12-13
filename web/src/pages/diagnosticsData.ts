import type { DiagnosticsHealth, TelemetryEvent, TelemetrySummary } from '../api';

const DAY_MS = 24 * 60 * 60 * 1_000;

export function utcRange(fromDate: string, toDate: string): { fromMs: number; toMs: number } | null {
  const from = Date.parse(`${fromDate}T00:00:00Z`);
  const toStart = Date.parse(`${toDate}T00:00:00Z`);
  if (!Number.isFinite(from) || !Number.isFinite(toStart) || from > toStart) return null;
  return { fromMs: from, toMs: toStart + DAY_MS };
}

export function defaultUtcRange(now = Date.now(), days = 7): { fromDate: string; toDate: string } {
  const toMs = now;
  const fromMs = now - (days - 1) * DAY_MS;
  return { fromDate: inputDate(fromMs), toDate: inputDate(toMs) };
}

export function inputDate(ms: number): string {
  return new Date(ms).toISOString().slice(0, 10);
}

export function percentileText(p50: number | null, p95: number | null, samples: number): string {
  if (p95 === null) return samples < 20 ? `p95 unavailable · ${samples} samples` : 'p95 unavailable';
  return `p50 ${formatMs(p50)} · p95 ${formatMs(p95)} · ${samples} samples`;
}

export function formatMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return 'unavailable';
  if (ms < 1_000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1_000).toFixed(1)} s`;
  return `${Math.floor(ms / 60_000)} m ${Math.round((ms % 60_000) / 1_000)} s`;
}

// Positive projection only. Never serialize a raw server record or untrusted
// message, arguments, detail fields, URLs or arbitrary client-selected IDs.
const code = (s?: string | null) => s && /^[a-zA-Z][a-zA-Z0-9_]{0,80}$/.test(s)
  && !/password|bearer|secret|cookie|token|api_?key|authorization_header/i.test(s) ? s : null;
const id = (s?: string | null) => s && /^(?:(?:task|turn|diag|tool|agent|request|boot|subagent|chat)-){0,4}(?:[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}|[0-9]{1,16})$/i.test(s) ? s : null;
function project(event: TelemetryEvent) {
  return {
    eventId: id(event.eventId), occurredAt: new Date(event.occurredAtMs).toISOString(),
    kind: code(event.kind), severity: code(event.severity), component: code(event.component),
    operation: code(event.operation), toolName: code(event.toolName), outcome: code(event.outcome),
    category: code(event.category), errorCode: code(event.errorCode), durationMs: event.durationMs,
    taskId: id(event.taskId), turnId: id(event.turnId), requestId: id(event.requestId),
    executionRoute: code(event.executionRoute),
  };
}
export function exportEventsJson(events: TelemetryEvent[], summary?: TelemetrySummary, health?: DiagnosticsHealth, browser?: string) {
  const metrics = summary?.totals;
  return JSON.stringify({
    exportedAt: new Date().toISOString(), provenance: 'server-sanitized telemetry events, selected page only',
    eventCount: events.length, events: events.map(project),
    range: summary && { fromMs: summary.fromMs, toMs: summary.toMs },
    totals: metrics && { calls:metrics.calls, success:metrics.success, failure:metrics.failure, timeout:metrics.timeout,
      cancelled:metrics.cancelled, errorRate:metrics.errorRate, averageDurationMs:metrics.averageDurationMs, maxDurationMs:metrics.maxDurationMs },
    tools: summary?.tools.map(t=>({tool:code(t.tool),calls:t.calls,success:t.success,failure:t.failure,
      timeout:t.timeout,medianMs:t.medianMs,p95Ms:t.p95Ms,maxDurationMs:t.maxDurationMs,samples:t.samples,errorCategory:code(t.errorCategory)})),
    categories:summary?.diagnostics.byCategory.map(b=>({category:code(b.key),count:b.count})),
    health:health && {
      checkedAtMs:health.checkedAtMs, platform:code(health.platform),schemaVersion:health.schemaVersion,
      version:/^\d+(?:\.\d+){1,4}$/.test(health.version)?health.version:null,
      sqliteVersion:/^\d+(?:\.\d+){1,4}$/.test(health.sqliteVersion??'')?health.sqliteVersion:null,
      activeTasks:health.activeTasks,pendingSubagents:health.pendingSubagents,failedSubagents:health.failedSubagents,
      finalizerFailures:health.finalizerFailures,dropped:health.dropped,browser:code(browser),
      checks:Object.fromEntries(Object.entries(health.checks).filter(([key,value])=>
        ['http','sqlite','catalog','schema','storage','workers','finalizers','mcp'].includes(key) &&
        ['Healthy','Degraded','Unavailable','Not Configured','Unknown'].includes(value))),
    },
  }, null, 2);
}

export function copySummary(event: TelemetryEvent): string {
  return Object.entries(project(event)).filter(([,value])=>value != null).map(([key,value])=>key+' '+value).join('\n');
}

export function downloadDiagnostics(data:string, name:string) {
  const url=URL.createObjectURL(new Blob([data],{type:'application/json'}));
  const link=document.createElement('a');
  link.href=url; link.download=name; document.body.append(link);
  try { link.click(); } finally { link.remove(); URL.revokeObjectURL(url); }
}
