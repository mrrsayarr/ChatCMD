import { AlertTriangle, ChevronLeft, ChevronRight, Copy, Download, ExternalLink, Gauge, RefreshCw, Search } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { api, type TelemetryEvent, type TelemetryEventsPage, type TelemetrySummary } from '../api';
import { ErrorState, Loading, PageHeading } from '../components';
import { formatAppNumber, tr } from '../i18n';
import { copySummary, defaultUtcRange, exportEventsJson, formatMs, percentileText, utcRange } from './diagnosticsData';

const PAGE_SIZE = 50;
const SEVERITIES = ['', 'warning', 'error', 'critical', 'info'];

export function DiagnosticsPage() {
  const initial = useMemo(() => defaultUtcRange(), []);
  const [fromDate, setFromDate] = useState(initial.fromDate);
  const [toDate, setToDate] = useState(initial.toDate);
  const range = useMemo(() => utcRange(fromDate, toDate), [fromDate, toDate]);
  const [summary, setSummary] = useState<TelemetrySummary>();
  const [summaryError, setSummaryError] = useState('');
  const [summaryLoading, setSummaryLoading] = useState(true);
  const [severity, setSeverity] = useState('');
  const [category, setCategory] = useState('');
  const [component, setComponent] = useState('');
  const [tool, setTool] = useState('');
  const [taskId, setTaskId] = useState('');
  const [searchDraft, setSearchDraft] = useState('');
  const [search, setSearch] = useState('');
  const [page, setPage] = useState(1);
  const [events, setEvents] = useState<TelemetryEventsPage>();
  const [eventsError, setEventsError] = useState('');
  const [eventsLoading, setEventsLoading] = useState(true);
  const [selected, setSelected] = useState<TelemetryEvent | null>(null);

  const loadSummary = useCallback(async () => {
    if (!range) { setSummaryError(tr('Select a valid date range.')); setSummaryLoading(false); return; }
    setSummaryLoading(true); setSummaryError('');
    try { setSummary(await api.telemetrySummary(range.fromMs, range.toMs)); }
    catch (reason) { setSummaryError(reason instanceof Error ? reason.message : tr('Could not load telemetry summary.')); }
    finally { setSummaryLoading(false); }
  }, [range]);

  const loadEvents = useCallback(async () => {
    if (!range) { setEventsError(tr('Select a valid date range.')); setEventsLoading(false); return; }
    setEventsLoading(true); setEventsError('');
    try {
      setEvents(await api.telemetryEvents({
        fromMs: range.fromMs, toMs: range.toMs, page, pageSize: PAGE_SIZE,
        severity: severity || undefined, category: category || undefined,
        component: component || undefined, tool: tool || undefined,
        taskId: taskId || undefined, q: search || undefined,
      }));
    } catch (reason) { setEventsError(reason instanceof Error ? reason.message : tr('Could not load diagnostics.')); }
    finally { setEventsLoading(false); }
  }, [range, page, severity, category, component, tool, taskId, search]);

  useEffect(() => { void loadSummary(); }, [loadSummary]);
  useEffect(() => { void loadEvents(); }, [loadEvents]);
  useEffect(() => { setPage(1); }, [range, severity, category, component, tool, taskId, search]);
  useEffect(() => { if (selected && events && !events.items.some((item) => item.eventId === selected.eventId)) setSelected(null); }, [events, selected]);

  return <div className="page-stack diagnostics-page">
    <PageHeading
      eyebrow={tr('OBSERVABILITY')}
      title={tr('Diagnostics Center')}
      body={tr('Persisted MCP tool activity and structured operational diagnostics from this ChatCMD database.')}
      actions={<button className="button secondary" type="button" onClick={() => { void loadSummary(); void loadEvents(); }} disabled={summaryLoading || eventsLoading}><RefreshCw className={summaryLoading || eventsLoading ? 'spin' : ''} />{tr('Refresh')}</button>}
    />
    <section className="panel diagnostics-range" aria-label={tr('Date range')}>
      <label>{tr('From')}<input type="date" value={fromDate} max={toDate} onChange={(event) => setFromDate(event.target.value)} /></label>
      <label>{tr('To')}<input type="date" value={toDate} min={fromDate} onChange={(event) => setToDate(event.target.value)} /></label>
      <span className="diagnostics-utc-note">{tr('All boundaries are UTC days.')}</span>
      {!range && <span className="diagnostics-inline-error"><AlertTriangle />{tr('The start date must not be after the end date.')}</span>}
    </section>

    {summaryLoading && !summary ? <Loading label={tr('Loading telemetry summary')} /> : summaryError && !summary ? <ErrorState message={summaryError} retry={() => void loadSummary()} /> : summary ? <SummarySection summary={summary} summaryError={summaryError} /> : null}

    <section className="panel diagnostics-filters" aria-label={tr('Diagnostic filters')}>
      <div className="diagnostics-filter-grid">
        <label>{tr('Severity')}<select value={severity} onChange={(event) => setSeverity(event.target.value)}>{SEVERITIES.map((value) => <option key={value || 'all'} value={value}>{value ? tr(value) : tr('All')}</option>)}</select></label>
        <label>{tr('Category')}<select value={category} onChange={(event) => setCategory(event.target.value)}><option value="">{tr('All')}</option>{(summary?.diagnostics.byCategory ?? []).map((bucket) => <option key={bucket.key} value={bucket.key}>{bucket.key} ({bucket.count})</option>)}</select></label>
        <label>{tr('Component')}<input value={component} placeholder="runtime" onChange={(event) => setComponent(event.target.value)} /></label>
        <label>{tr('Tool')}<input value={tool} placeholder="fs_read_text" onChange={(event) => setTool(event.target.value)} /></label>
        <label>{tr('Task ID')}<input value={taskId} placeholder="task-…" onChange={(event) => setTaskId(event.target.value)} /></label>
        <label className="diagnostics-search">{tr('Search')}<span><input value={searchDraft} onChange={(event) => setSearchDraft(event.target.value)} onKeyDown={(event) => { if (event.key === 'Enter') setSearch(searchDraft.trim()); }} placeholder={tr('Message or operation')} /><button className="button secondary" type="button" onClick={() => setSearch(searchDraft.trim())}><Search />{tr('Search')}</button></span></label>
      </div>
      {events && <p className="diagnostics-count">{tr('{count} matching events', { count: formatAppNumber(events.total) })} · {tr('{count} events dropped by the bounded queue', { count: formatAppNumber(events.droppedByQueue) })}</p>}
    </section>

    {eventsLoading && !events ? <Loading label={tr('Loading diagnostics')} /> : eventsError && !events ? <ErrorState message={eventsError} retry={() => void loadEvents()} /> : events ? <EventsSection events={events} loading={eventsLoading} error={eventsError} selected={selected} onSelect={setSelected} onPage={setPage} /> : null}
  </div>;
}

function SummarySection({ summary, summaryError }: { summary: TelemetrySummary; summaryError: string }) {
  const maxDaily = Math.max(1, ...summary.daily.map((point) => point.calls));
  return <>
    {summaryError && <div className="diagnostics-banner" role="status"><AlertTriangle />{summaryError}</div>}
    <section className="card-grid diagnostics-summary" aria-label={tr('Telemetry summary')}>
      <Metric label={tr('Tool calls')} value={formatAppNumber(summary.totals.calls)} detail={tr('Persisted in the selected range')} />
      <Metric label={tr('Error rate')} value={`${(summary.totals.errorRate * 100).toFixed(1)}%`} detail={`${formatAppNumber(summary.totals.failure)} ${tr('failed')} · ${formatAppNumber(summary.totals.timeout)} ${tr('timed out')}`} />
      <Metric label={tr('Average latency')} value={formatMs(summary.totals.averageDurationMs)} detail={tr('Measured tool duration')} />
      <Metric label={tr('Slowest call')} value={formatMs(summary.totals.maxDurationMs)} detail={tr('Maximum observed duration')} />
      <Metric label={tr('Diagnostics')} value={formatAppNumber(summary.diagnostics.total)} detail={tr('Warning, error and critical events')} />
    </section>
    <section className="panel">
      <header className="panel-title"><div><span className="eyebrow">{tr('HISTORY')}</span><h2>{tr('Daily tool calls')}</h2></div><span className="diagnostics-utc-note">{tr('UTC')}</span></header>
      {summary.daily.length ? <div className="diagnostics-bars" role="img" aria-label={tr('Daily tool call counts')}>{summary.daily.map((point) => <div key={point.date} className="diagnostics-bar" title={`${point.date}: ${point.calls} calls · ${formatMs(point.averageDurationMs)} avg`}><i style={{ height: `${Math.max(4, Math.round((point.calls / maxDaily) * 100))}%` }} /><span>{point.date.slice(5)}</span></div>)}</div> : <div className="inline-empty">{tr('No tool calls recorded in this range.')}</div>}
    </section>
    <section className="panel">
      <header className="panel-title"><div><span className="eyebrow">{tr('MCP PERFORMANCE')}</span><h2>{tr('Tool breakdown')}</h2></div></header>
      {summary.tools.length ? <div className="data-table-wrap"><table className="data-table"><thead><tr><th>{tr('Tool')}</th><th>{tr('Calls')}</th><th>{tr('Success')}</th><th>{tr('Failure')}</th><th>{tr('Timeout')}</th><th>{tr('Average')}</th><th>{tr('Max')}</th><th>{tr('Percentiles')}</th></tr></thead><tbody>{summary.tools.map((tool) => <tr key={tool.tool}><td><code>{tool.tool}</code></td><td>{formatAppNumber(tool.calls)}</td><td>{formatAppNumber(tool.success)}</td><td>{formatAppNumber(tool.failure)}</td><td>{formatAppNumber(tool.timeout)}</td><td>{formatMs(tool.averageDurationMs)}</td><td>{formatMs(tool.maxDurationMs)}</td><td title={percentileText(tool.p50Ms, tool.p95Ms, tool.samples)}>{percentileText(tool.p50Ms, tool.p95Ms, tool.samples)}</td></tr>)}</tbody></table></div> : <div className="inline-empty">{tr('No tool metrics yet.')}</div>}
    </section>
  </>;
}

function EventsSection({ events, loading, error, selected, onSelect, onPage }: { events: TelemetryEventsPage; loading: boolean; error: string; selected: TelemetryEvent | null; onSelect: (event: TelemetryEvent | null) => void; onPage: (page: number) => void }) {
  const pages = Math.max(1, Math.ceil(events.total / events.pageSize));
  return <section className={`panel diagnostics-events ${loading ? 'is-loading' : ''}`}>
    <header className="panel-title"><div><span className="eyebrow">{tr('ERROR & DIAGNOSTICS')}</span><h2>{tr('Diagnostic events')}</h2></div><span className="diagnostics-utc-note">{tr('Page {page} of {pages}', { page: formatAppNumber(events.page), pages: formatAppNumber(pages) })}</span></header>
    {error && <div className="diagnostics-banner" role="status"><AlertTriangle />{error}</div>}
    <div className="diagnostics-events-body">
      <div className="data-table-wrap diagnostics-events-table">
        {events.items.length ? <table className="data-table"><thead><tr><th>{tr('Time')}</th><th>{tr('Severity')}</th><th>{tr('Category')}</th><th>{tr('Component')}</th><th>{tr('Operation')}</th><th>{tr('Outcome')}</th><th>{tr('Duration')}</th><th>{tr('Task')}</th></tr></thead><tbody>{events.items.map((event) => <tr key={event.eventId} className={selected?.eventId === event.eventId ? 'selected' : ''} tabIndex={0} onClick={() => onSelect(event)} onKeyDown={(keyboard) => { if (keyboard.key === 'Enter' || keyboard.key === ' ') { keyboard.preventDefault(); onSelect(event); } }}><td><time dateTime={event.occurredAt}>{new Date(event.occurredAt).toLocaleString()}</time></td><td><span className={`diagnostics-severity ${event.severity}`}>{event.severity}</span></td><td>{event.category ?? '—'}</td><td>{event.component}</td><td><code>{event.operation}</code></td><td>{event.outcome}</td><td>{event.durationMs === null || event.durationMs === undefined ? '—' : formatMs(event.durationMs)}</td><td>{event.taskId ? <Link to={`/tasks/${encodeURIComponent(event.taskId)}`} onClick={(click) => click.stopPropagation()}>{event.taskId}</Link> : '—'}</td></tr>)}</tbody></table> : <div className="inline-empty">{tr('No diagnostics match these filters.')}</div>}
      </div>
      {selected && <EventDetails event={selected} onClose={() => onSelect(null)} />}
    </div>
    <footer className="diagnostics-pagination"><button className="button secondary" type="button" disabled={events.page <= 1 || loading} onClick={() => onPage(events.page - 1)}><ChevronLeft />{tr('Previous')}</button><span>{tr('Page {page} of {pages}', { page: formatAppNumber(events.page), pages: formatAppNumber(pages) })}</span><button className="button secondary" type="button" disabled={events.page >= pages || loading} onClick={() => onPage(events.page + 1)}>{tr('Next')}<ChevronRight /></button></footer>
  </section>;
}

function EventDetails({ event, onClose }: { event: TelemetryEvent; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => { try { await navigator.clipboard.writeText(copySummary(event)); setCopied(true); window.setTimeout(() => setCopied(false), 1500); } catch { setCopied(false); } };
  const download = () => {
    const blob = new Blob([exportEventsJson([event])], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url; anchor.download = `chatcmd-diagnostic-${event.eventId}.json`;
    document.body.append(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(url);
  };
  return <aside className="diagnostics-details" aria-label={tr('Diagnostic details')}>
    <header><div><span className={`diagnostics-severity ${event.severity}`}>{event.severity}</span><strong>{event.category ?? event.operation}</strong></div><button className="button secondary" type="button" onClick={onClose}>{tr('Close')}</button></header>
    <dl>
      <Detail label={tr('Time')} value={event.occurredAt} />
      <Detail label={tr('Operation')} value={event.operation} />
      <Detail label={tr('Component')} value={event.component} />
      <Detail label={tr('Tool')} value={event.toolName ?? '—'} />
      <Detail label={tr('Error code')} value={event.errorCode ?? '—'} />
      <Detail label={tr('Outcome')} value={event.outcome} />
      <Detail label={tr('Duration')} value={event.durationMs === null || event.durationMs === undefined ? '—' : formatMs(event.durationMs)} />
      <Detail label={tr('Retryable')} value={event.retryable === null || event.retryable === undefined ? tr('Unknown') : event.retryable ? tr('Yes') : tr('No')} />
      <Detail label={tr('Task')} value={event.taskId ? <Link to={`/tasks/${encodeURIComponent(event.taskId)}`}>{event.taskId} <ExternalLink /></Link> : '—'} />
      <Detail label={tr('Turn')} value={event.turnId ?? '—'} />
      <Detail label={tr('Request')} value={event.requestId ?? '—'} />
      <Detail label={tr('Execution route')} value={event.executionRoute ?? '—'} />
      <Detail label={tr('Provenance')} value={event.provenance} />
      <Detail label={tr('Message')} value={event.message ?? '—'} />
    </dl>
    {event.details !== undefined && event.details !== null && <pre className="diagnostics-details-json">{JSON.stringify(event.details, null, 2)}</pre>}
    <div className="diagnostics-details-actions">
      <button className="button secondary" type="button" onClick={() => void copy()}><Copy />{copied ? tr('Copied') : tr('Copy summary')}</button>
      <button className="button secondary" type="button" onClick={download}><Download />{tr('Export JSON')}</button>
    </div>
    <Troubleshooting event={event} />
  </aside>;
}

function Troubleshooting({ event }: { event: TelemetryEvent }) {
  const steps: string[] = [];
  if (event.category === 'USER_MESSAGE_SYNC') steps.push(tr('Call agent_user_message with the exact current user message and the same turnId before other tools.'));
  if (event.category === 'WINDOWS_RUNTIME') steps.push(tr('Check that the executable exists on PATH and try its explicit extension (for example npm.cmd).'));
  if (event.category === 'WATCHDOG_INTERRUPTION' || event.category === 'FINALIZER_MISSING') steps.push(tr('Check whether the agent was still reasoning. A late finalizer reopens the turn; an inactivity release is not a success.'));
  if (event.category === 'AUTHORIZATION') steps.push(tr('Review the agent tool allowlist, approval grants and workspace scopes.'));
  if (event.category === 'SUBAGENT_STARTUP' || event.category === 'BROWSER_EXTENSION') steps.push(tr('Check the subagent run, browser extension connection and fallback attempt state.'));
  if (!steps.length) steps.push(tr('Use the correlation IDs above in the task timeline before retrying the operation.'));
  return <div className="diagnostics-troubleshooting"><strong>{tr('Suggested next steps')}</strong><ul>{steps.map((step) => <li key={step}>{step}</li>)}</ul></div>;
}

function Detail({ label, value }: { label: string; value: ReactNode }) {
  return <><dt>{label}</dt><dd>{value}</dd></>;
}

function Metric({ label, value, detail }: { label: string; value: string; detail: string }) {
  return <article className="metric-card"><span className="metric-icon"><Gauge /></span><div><span>{label}</span><strong>{value}</strong><small>{detail}</small></div></article>;
}
