import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TelemetrySummary } from '../api';
import { DiagnosticsProfiler } from '../pages/DiagnosticsProfiler';

const summary: TelemetrySummary = {
  fromMs: 0, toMs: 1, from: '', to: '',
  totals: { calls: 15, success: 11, failure: 2, timeout: 2, cancelled: 0, averageDurationMs: 30, maxDurationMs: 900, errorRate: 0.26 },
  tools: [
    { tool: 'fast_tool', calls: 10, success: 9, failure: 1, timeout: 0, cancelled: 0, averageDurationMs: 15, maxDurationMs: 50, medianMs: 12, p50Ms: 12, p95Ms: 40, samples: 10 },
    { tool: 'slow_tool', calls: 5, success: 2, failure: 1, timeout: 2, cancelled: 0, averageDurationMs: 100, maxDurationMs: 900, medianMs: 90, p50Ms: null, p95Ms: null, samples: 2, errorCategory: 'network' },
  ],
  daily: [], diagnostics: { total: 0, bySeverity: [], byCategory: [] },
};

describe('DiagnosticsProfiler', () => {
  it('shows failure and timeout counts separately and highlights outliers', () => {
    render(<DiagnosticsProfiler summary={summary} />);
    expect(screen.getAllByText('slow_tool').find((node) => node.closest('strong'))?.closest('strong')).toHaveTextContent('900 ms');
    expect(screen.getByText('Highest failure rate').parentElement).toHaveTextContent('slow_tool · 60.0%');
    const row = screen.getAllByText('slow_tool').find((node) => node.closest('tr'))?.closest('tr');
    expect(row).not.toBeNull();
    expect(within(row as HTMLElement).getByText('1')).toBeInTheDocument();
    expect(within(row as HTMLElement).getByText('2')).toBeInTheDocument();
    expect(screen.getByText(/Percentiles are calculated from recorded samples/i)).toBeInTheDocument();
  });

  it('sorts columns and expands an individual tool detail row', () => {
    render(<DiagnosticsProfiler summary={summary} />);
    fireEvent.click(screen.getByRole('button', { name: /Failure rate/ }));
    expect(screen.getAllByRole('row')[1]).toHaveTextContent('slow_tool');
    fireEvent.click(within(screen.getAllByRole('row')[1]).getByRole('button', { name: 'Details' }));
    expect(screen.getByText(/Sample count: 2/)).toBeInTheDocument();
    expect(screen.getByText(/Most common error: network/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Hide' })).toHaveAttribute('aria-expanded', 'true');
  });
});
