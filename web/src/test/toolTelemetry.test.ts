import { describe, expect, it } from 'vitest';
import type { ToolTelemetrySnapshot } from '../api';
import { formatDuration, summarizeToolTelemetry } from '../settings/toolTelemetry';

function snapshot(metrics: ToolTelemetrySnapshot['metrics']): ToolTelemetrySnapshot {
  return {
    enabled: true,
    activeOperations: [],
    activeOperationsTotal: 0,
    activeOperationsOmitted: 0,
    metrics,
    progressEvents: { emitted: 0, coalesced: 0, dropped: 0 },
    eventProjection: { receivedBytes: 0, persistedBytes: 0, realtimeBytes: 0, externalizedBytes: 0, redactions: 0, truncatedEvents: 0, externalizationFailures: 0 },
    artifactBytes: 0,
    blobBytes: 0,
    operationJournalActive: 0,
    subagentLeaseExpired: { heartbeat: 0, hardDeadline: 0, workerRestart: 0 },
    historySize: 0,
    historyLimit: 1024,
  };
}

function metric(overrides: Partial<ToolTelemetrySnapshot['metrics'][number]>): ToolTelemetrySnapshot['metrics'][number] {
  return {
    tool: 'fs_read_text', class: 'read', status: 'success', calls: 1, durationMs: 10,
    maxDurationMs: 10, queueWaitMs: 0, filesScanned: 0, entriesScanned: 0, bytesRead: 0,
    bytesWritten: 0, outputBytes: 0, progressEvents: 0, retries: 0, truncations: 0,
    artifactExternalizations: 0, ...overrides,
  };
}

describe('tool telemetry summary', () => {
  it('aggregates real counts and never invents samples', () => {
    const summary = summarizeToolTelemetry(snapshot([
      metric({ tool: 'fs_read_text', status: 'success', calls: 3, durationMs: 300, maxDurationMs: 180 }),
      metric({ tool: 'shell_wait', status: 'timeout', calls: 1, durationMs: 5_000, maxDurationMs: 5_000 }),
      metric({ tool: 'git_status', status: 'failure', calls: 2, durationMs: 200, maxDurationMs: 150 }),
      metric({ tool: 'shell_wait', status: 'cancelled', calls: 1, durationMs: 50, maxDurationMs: 50 }),
    ]));
    expect(summary).toEqual({ calls: 7, success: 3, failure: 2, cancelled: 1, timeout: 1, averageMs: 793, maxMs: 5_000 });
    expect(summarizeToolTelemetry(snapshot([]))).toMatchObject({ calls: 0, averageMs: 0, maxMs: 0 });
  });

  it('formats durations without fake precision', () => {
    expect(formatDuration(0)).toBe('0 ms');
    expect(formatDuration(42)).toBe('42 ms');
    expect(formatDuration(1_250)).toBe('1.3 s');
    expect(formatDuration(65_000)).toBe('1 m 5 s');
  });
});
