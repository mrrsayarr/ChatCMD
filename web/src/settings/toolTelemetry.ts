import type { ToolTelemetrySnapshot } from '../api';

export function summarizeToolTelemetry(snapshot: ToolTelemetrySnapshot) {
  let calls = 0;
  let success = 0;
  let failure = 0;
  let cancelled = 0;
  let timeout = 0;
  let durationMs = 0;
  let maxMs = 0;
  for (const metric of snapshot.metrics) {
    calls += metric.calls;
    durationMs += metric.durationMs;
    maxMs = Math.max(maxMs, metric.maxDurationMs);
    if (metric.status === 'success') success += metric.calls;
    else if (metric.status === 'failure') failure += metric.calls;
    else if (metric.status === 'cancelled') cancelled += metric.calls;
    else if (metric.status === 'timeout') timeout += metric.calls;
  }
  return {
    calls,
    success,
    failure,
    cancelled,
    timeout,
    averageMs: calls ? Math.round(durationMs / calls) : 0,
    maxMs,
  };
}

export function formatDuration(ms: number) {
  if (!Number.isFinite(ms) || ms <= 0) return '0 ms';
  if (ms < 1_000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1_000).toFixed(1)} s`;
  const minutes = Math.floor(ms / 60_000);
  const seconds = Math.round((ms % 60_000) / 1_000);
  return `${minutes} m ${seconds} s`;
}
