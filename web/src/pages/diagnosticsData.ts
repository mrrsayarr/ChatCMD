import type { TelemetryEvent } from '../api';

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

export function exportEventsJson(events: TelemetryEvent[]): string {
  return JSON.stringify(
    {
      exportedAt: new Date().toISOString(),
      provenance: 'server-sanitized telemetry events',
      eventCount: events.length,
      events,
    },
    null,
    2,
  );
}

export function copySummary(event: TelemetryEvent): string {
  return [
    `ChatCMD diagnostic ${event.eventId}`,
    `time: ${event.occurredAt}`,
    `severity: ${event.severity}`,
    `category: ${event.category ?? 'n/a'}`,
    `component: ${event.component}`,
    `operation: ${event.operation}`,
    `outcome: ${event.outcome}`,
    `error: ${event.errorCode ?? 'n/a'}`,
    `task: ${event.taskId ?? 'n/a'}`,
    `turn: ${event.turnId ?? 'n/a'}`,
    `message: ${event.message ?? 'n/a'}`,
  ].join('\n');
}
