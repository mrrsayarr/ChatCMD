import { describe, expect, it } from 'vitest';
import type { TelemetryEvent } from '../api';
import { copySummary, defaultUtcRange, exportEventsJson, formatMs, percentileText, utcRange } from '../pages/diagnosticsData';

const event: TelemetryEvent = {
  eventId: 'diag-1',
  occurredAtMs: 1_700_000_000_000,
  occurredAt: '2023-11-14T22:13:20Z',
  kind: 'diagnostic',
  severity: 'warning',
  component: 'runtime',
  operation: 'finalization_watchdog',
  toolName: null,
  category: 'WATCHDOG_INTERRUPTION',
  errorCode: 'finalizer_timeout',
  outcome: 'interrupted',
  durationMs: null,
  taskId: 'task-1',
  turnId: 'turn-1',
  requestId: null,
  agentId: null,
  executionRoute: null,
  retryable: true,
  origin: 'server',
  message: 'no finalizer',
  details: { reason: 'test' },
  provenance: 'measured',
};

describe('diagnostics data helpers', () => {
  it('builds UTC day ranges and rejects inverted dates', () => {
    expect(utcRange('2026-01-01', '2026-01-01')).toEqual({
      fromMs: Date.parse('2026-01-01T00:00:00Z'),
      toMs: Date.parse('2026-01-02T00:00:00Z'),
    });
    expect(utcRange('2026-01-02', '2026-01-01')).toBeNull();
    expect(utcRange('not-a-date', '2026-01-01')).toBeNull();
  });

  it('derives a bounded default range', () => {
    const now = Date.parse('2026-01-10T12:00:00Z');
    expect(defaultUtcRange(now, 7)).toEqual({ fromDate: '2026-01-04', toDate: '2026-01-10' });
  });

  it('never presents a percentile without enough samples', () => {
    expect(percentileText(null, null, 5)).toBe('p95 unavailable · 5 samples');
    expect(percentileText(10, 30, 20)).toBe('p50 10 ms · p95 30 ms · 20 samples');
  });

  it('formats durations with honest units', () => {
    expect(formatMs(null)).toBe('unavailable');
    expect(formatMs(42)).toBe('42 ms');
    expect(formatMs(1_250)).toBe('1.3 s');
    expect(formatMs(65_000)).toBe('1 m 5 s');
  });

  it('exports only the server-sanitized event payload', () => {
    const exported = JSON.parse(exportEventsJson([event]));
    expect(exported.eventCount).toBe(1);
    expect(exported.events[0].eventId).toBe('diag-1');
    expect(exported.provenance).toContain('server-sanitized');
  });

  it('builds a safe clipboard summary', () => {
    const summary = copySummary(event);
    for (const expected of ['diag-1', 'WATCHDOG_INTERRUPTION', 'task-1', 'turn-1', 'finalizer_timeout']) {
      expect(summary).toContain(expected);
    }
  });
});
