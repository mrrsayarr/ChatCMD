import { useMemo, useState } from 'react';
import type { TelemetrySummary, TelemetryToolSummary } from '../api';
import { formatAppNumber, tr } from '../i18n';
import { formatMs } from './diagnosticsData';
import './DiagnosticsProfiler.css';

type SortKey = 'tool' | 'calls' | 'failureRate' | 'failure' | 'timeout' | 'averageDurationMs' | 'maxDurationMs' | 'medianMs' | 'p95Ms';
type SortState = { key: SortKey; direction: 'asc' | 'desc' };

export function DiagnosticsProfiler({ summary }: { summary: TelemetrySummary }) {
  const [sort, setSort] = useState<SortState>({ key: 'calls', direction: 'desc' });
  const [expanded, setExpanded] = useState<string | null>(null);
  const tools = summary.tools;
  const slowest = tools.filter(t => t.samples > 0).reduce<TelemetryToolSummary | null>((best, item) => !best || item.maxDurationMs > best.maxDurationMs ? item : best, null);
  const highestFailure = tools.filter((item) => item.calls > 0 && item.failure + item.timeout > 0).reduce<TelemetryToolSummary | null>((best, item) => !best || rate(item) > rate(best) ? item : best, null);
  const sorted = useMemo(() => [...tools].sort((a, b) => {
    const left = value(a, sort.key); const right = value(b, sort.key);
    const compare = typeof left === 'string' && typeof right === 'string' ? left.localeCompare(right) : (left as number) - (right as number);
    return (sort.direction === 'asc' ? compare : -compare) || a.tool.localeCompare(b.tool);
  }), [tools, sort]);
  const changeSort = (key: SortKey) => setSort((current) => ({ key, direction: current.key === key && current.direction === 'desc' ? 'asc' : 'desc' }));
  const columns: Array<[SortKey, string]> = [['tool', 'Tool'], ['calls', 'Calls'], ['failureRate', 'Failure rate'], ['failure', 'Failed'], ['timeout', 'Timed out'], ['averageDurationMs', 'Average'], ['maxDurationMs', 'Max'], ['medianMs', 'Median'], ['p95Ms', 'p95']];

  return <section className="panel diagnostics-profiler" aria-label={tr('MCP performance profiler')}>
    <header className="panel-title"><div><span className="eyebrow">{tr('MCP PERFORMANCE')}</span><h2>{tr('Tool profiler')}</h2></div></header>
    <p className="diagnostics-profiler-note">{tr('Percentiles are calculated from recorded samples. p95 requires 20 durations. Failure rate includes timeouts. Durations include authorization and waiting inside the tool call.')}</p>
    <div className="diagnostics-profiler-highlights" aria-label={tr('Performance highlights')}>
      <div><span>{tr('Slowest tool')}</span><strong>{slowest ? <><code>{slowest.tool}</code> · {formatMs(slowest.maxDurationMs)}</> : '—'}</strong></div>
      <div><span>{tr('Highest failure rate')}</span><strong>{highestFailure ? <><code>{highestFailure.tool}</code> · {rate(highestFailure).toFixed(1)}%</> : '—'}</strong></div>
    </div>
    {tools.length ? <div className="data-table-wrap diagnostics-profiler-table"><table className="data-table">
      <thead><tr>{columns.map(([key, label]) => <th key={key} aria-sort={sort.key === key ? (sort.direction === 'asc' ? 'ascending' : 'descending') : 'none'}><button type="button" className="diagnostics-profiler-sort" onClick={() => changeSort(key)}>{tr(label)}{sort.key === key ? (sort.direction === 'asc' ? ' ↑' : ' ↓') : ''}</button></th>)}<th>{tr('Details')}</th></tr></thead>
      <tbody>{sorted.map((item) => <tr key={item.tool}>
        <td><code>{item.tool}</code></td><td>{formatAppNumber(item.calls)}</td><td>{rate(item).toFixed(1)}%</td><td>{formatAppNumber(item.failure)}</td><td>{formatAppNumber(item.timeout)}</td><td>{item.samples ? formatMs(item.averageDurationMs) : '—'}</td><td>{item.samples ? formatMs(item.maxDurationMs) : '—'}</td><td>{item.medianMs == null ? '—' : item.medianMs + ' ms'}</td><td>{formatMs(item.p95Ms)}</td>
        <td><button type="button" className="button secondary diagnostics-profiler-toggle" aria-expanded={expanded === item.tool} onClick={() => setExpanded(expanded === item.tool ? null : item.tool)}>{expanded === item.tool ? tr('Hide') : tr('Details')}</button></td>
      </tr>)}{expanded && sorted.filter((item) => item.tool === expanded).map((item) => <tr key={`${item.tool}-details`}><td colSpan={10}><div className="diagnostics-profiler-detail"><strong><code>{item.tool}</code></strong><span>{tr('Successful')}: {formatAppNumber(item.success)}</span><span>{tr('Failed')}: {formatAppNumber(item.failure)}</span><span>{tr('Timed out')}: {formatAppNumber(item.timeout)}</span><span>{tr('Cancelled')}: {formatAppNumber(item.cancelled)}</span><span>{tr('Sample count')}: {formatAppNumber(item.samples)}</span><span>{tr('Median')}: {item.medianMs == null ? '—' : item.medianMs + ' ms'}</span><span>{tr('p95')}: {formatMs(item.p95Ms)}</span>{item.errorCategory && <span>{tr('Most common error')}: {item.errorCategory}</span>}</div></td></tr>)}</tbody>
    </table></div> : <div className="inline-empty">{tr('No tool metrics yet.')}</div>}
  </section>;
}

function rate(tool: TelemetryToolSummary) { return tool.calls ? ((tool.failure + tool.timeout) / tool.calls) * 100 : 0; }
function value(tool: TelemetryToolSummary, key: SortKey): string | number {
  if (key === 'tool') return tool.tool;
  if (key === 'failureRate') return rate(tool);
  if (key === 'medianMs') return tool.medianMs ?? -1;
  if (key === 'p95Ms') return tool.p95Ms ?? -1;
  return tool[key];
}
