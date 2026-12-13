import { AlertTriangle, ChevronLeft, ChevronRight, Copy, Download, ExternalLink, Gauge, RefreshCw, Search } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { Link } from 'react-router-dom';
import { api, type DiagnosticsHealth, type TelemetryEvent, type TelemetryEventsPage, type TelemetrySummary } from '../api';
import { ErrorState, Loading, PageHeading } from '../components';
import { formatAppNumber, tr } from '../i18n';
import { copySummary, defaultUtcRange, exportEventsJson, formatMs, downloadDiagnostics, utcRange } from './diagnosticsData';

import { DiagnosticsProfiler } from './DiagnosticsProfiler';
import { DiagnosticsTimeline } from './DiagnosticsTimeline';
import { HealthChecks, Troubleshooting, type BrowserCheck } from './DiagnosticEvidence';
import { diagnosticsBrowserStatus } from '../chatgptBridge';
import { useDiagnosticUpdates } from './useDiagnosticUpdates';
import './DiagnosticsCenter.css';

const sections = ['Overview','MCP performance','Subagent timeline','Errors','Health checks'] as const;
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

  const [section,setSection]=useState<typeof sections[number]>('Overview');
  const [health,setHealth]=useState<DiagnosticsHealth>();
  const [healthError,setHealthError]=useState(false);
  const [browser,setBrowser]=useState<BrowserCheck>();
  const {revision,activity,refresh,connection,stale}=useDiagnosticUpdates();
  const showEvents=section==='Overview'||section==='Errors';
  const livePage=page===1 && !selected ? activity : 0;

  useEffect(()=>{
    if(!range) return;
    const {fromMs,toMs}=range;
    const controller=new AbortController();
    const {signal}=controller;
    setSummaryLoading(true); setSummaryError(''); setSummary(undefined);
    void api.telemetrySummary(fromMs,toMs,signal).then(value=>{if(!signal.aborted)setSummary(value);})
      .catch(()=>{if(!signal.aborted)setSummaryError(tr('Could not load telemetry summary.'));})
      .finally(()=>{if(!signal.aborted)setSummaryLoading(false);});
    return ()=>controller.abort();
  },[range,revision]);

  useEffect(()=>{
    if(!range) return;
    const controller=new AbortController();
    const {signal}=controller;
    setHealthError(false);
    void api.diagnosticsHealth(range.fromMs,range.toMs,signal)
      .then(value=>{if(!signal.aborted)setHealth(value);})
      .catch(()=>{if(!signal.aborted){setHealth(undefined);setHealthError(true);}});
    return ()=>controller.abort();
  },[range,revision,activity]);

  useEffect(()=>{
    let active=true;
    setBrowser(undefined);
    void diagnosticsBrowserStatus().then(value=>{if(active)setBrowser(value);});
    return ()=>{active=false;};
  },[revision,section]);

  useEffect(()=>{
    if(!range||!showEvents)return;
    const controller=new AbortController();
    const {signal}=controller;
    setEventsLoading(true);setEventsError('');
    void api.telemetryEvents({...range,page,pageSize:PAGE_SIZE,
      severity:severity || (section==='Errors'?'issues':undefined),category,component,tool,taskId,q:search},signal)
      .then(value=>{if(!signal.aborted)setEvents(value);})
      .catch(()=>{if(!signal.aborted){setEvents(undefined);setEventsError(tr('Could not load diagnostics.'));}})
      .finally(()=>{if(!signal.aborted)setEventsLoading(false);});
    return ()=>controller.abort();
  },[range,page,severity,category,component,tool,taskId,search,revision,livePage,section,showEvents]);
  useEffect(()=>{setHealth(undefined);setSelected(null);setEvents(undefined);},[range]);
  const connectionLabel=browser ? browser.connected ? 'Connected' : 'Unavailable' : 'Unknown';
  const canExport=!stale && range && health && summary && events && !eventsLoading && !summaryLoading && showEvents;
  useEffect(() => { setPage(1); }, [range, severity, category, component, tool, taskId, search]);
  useEffect(() => { if (selected && events && !events.items.some((item) => item.eventId === selected.eventId)) setSelected(null); }, [events, selected]);

  return <div className="page-stack diagnostics-page">
    <PageHeading
      eyebrow={tr('OBSERVABILITY')}
      title={tr('Diagnostics Center')}
      body={tr('Persisted MCP tool activity and structured operational diagnostics from this ChatCMD database.')}
      actions={<button className="button secondary" type="button" onClick={refresh} disabled={summaryLoading && !!range}><RefreshCw className={summaryLoading || eventsLoading ? 'spin' : ''} />{tr('Refresh')}</button>}
    />
    <nav className="diag-tabs" aria-label={tr('Diagnostics sections')}>{sections.map(name=>
      <button key={name} aria-current={section===name?'page':undefined} onClick={()=>{
        if(section===name)return;
        setSection(name);setSelected(null);setPage(1);setSeverity('');setEvents(undefined);
        if(stale)refresh();
      }}>{tr(name)}</button>)}</nav>
    <section className="panel diagnostics-range" aria-label={tr('Date range')}>
      <label>{tr('From')}<input type="date" value={fromDate} max={toDate} onChange={(event) => setFromDate(event.target.value)} /></label>
      <label>{tr('To')}<input type="date" value={toDate} min={fromDate} onChange={(event) => setToDate(event.target.value)} /></label>
      <span className="diagnostics-utc-note">{tr('All boundaries are UTC days.')}</span>
      <span className="diag-live" role="status" data-live={connection==='online'}>{tr(connection)}{stale || connection!=='online'?' · '+tr('Snapshot may be stale. Refresh for latest totals.'):''}</span>
      {showEvents && <button className="button secondary" disabled={!canExport} onClick={()=>{
        if(canExport && events)downloadDiagnostics(exportEventsJson(events.items,summary,health,connectionLabel),'chatcmd-diagnostics.json');
      }}><Download/>{tr('Export snapshot')}</button>}
      {!range && <span className="diagnostics-inline-error"><AlertTriangle />{tr('The start date must not be after the end date.')}</span>}
    </section>

    {range && <>
    {healthError && <p role="alert">{tr('Health checks unavailable. Refresh to retry.')}</p>}
    {section==='Health checks' && (health?<HealthChecks health={health} browser={browser}/>:!healthError && <Loading label={tr('Checking health')} />)}
    {section==='Subagent timeline' && <DiagnosticsTimeline key={range.fromMs+'-'+range.toMs} range={range} revision={revision+activity}/>}
    {(section==='Overview'||section==='MCP performance') && (summaryLoading ? <Loading label={tr('Loading telemetry summary')} /> : summaryError ? <ErrorState message={summaryError} retry={refresh}/> : summary ?
      section==='MCP performance' ? <DiagnosticsProfiler summary={summary}/> :
      <SummarySection summary={summary} health={health} browser={connectionLabel}/> : null)}
    {showEvents && <>
    <section className="panel diagnostics-filters" aria-label={tr('Diagnostic filters')}>
      <div className="diagnostics-filter-grid">
        <label>{tr('Severity')}<select value={severity} onChange={(event) => setSeverity(event.target.value)}>{SEVERITIES.filter(v=>section!=='Errors'||v!=='info').map((value) => <option key={value || 'all'} value={value}>{value ? tr(value) : tr('All')}</option>)}</select></label>
        <label>{tr('Category')}<select value={category} onChange={(event) => setCategory(event.target.value)}><option value="">{tr('All')}</option>{(summary?.diagnostics.byCategory ?? []).map((bucket) => <option key={bucket.key} value={bucket.key}>{bucket.key} ({bucket.count})</option>)}</select></label>
        <label>{tr('Component')}<input value={component} placeholder="runtime" onChange={(event) => setComponent(event.target.value)} /></label>
        <label>{tr('Tool')}<input value={tool} placeholder="fs_read_text" onChange={(event) => setTool(event.target.value)} /></label>
        <label>{tr('Task ID')}<input value={taskId} placeholder="task-…" onChange={(event) => setTaskId(event.target.value)} /></label>
        <label className="diagnostics-search">{tr('Search')}<span><input value={searchDraft} onChange={(event) => setSearchDraft(event.target.value)} onKeyDown={(event) => { if (event.key === 'Enter') setSearch(searchDraft.trim()); }} placeholder={tr('Code, request or operation')} /><button className="button secondary" type="button" onClick={() => setSearch(searchDraft.trim())}><Search />{tr('Search')}</button></span></label>
      </div>
      {events && <p className="diagnostics-count">{tr('{count} matching events', { count: formatAppNumber(events.total) })} · {tr('{count} events dropped by the bounded queue', { count: formatAppNumber(events.droppedByQueue) })}</p>}
    </section>

    {eventsLoading && !events ? <Loading label={tr('Loading diagnostics')} /> : eventsError && !events ? <ErrorState message={eventsError} retry={refresh} /> : events ? <EventsSection events={events} loading={eventsLoading} error={eventsError} selected={selected} onSelect={setSelected} onPage={setPage} /> : null}
    </>}
    </>}
  </div>;
}

function SummarySection({ summary, health, browser }: { summary: TelemetrySummary; health?: DiagnosticsHealth; browser:string }) {
  const maxDaily = Math.max(1, ...summary.daily.map((point) => point.calls));
  return <>
    <section className="card-grid diagnostics-summary" aria-label={tr('Telemetry summary')}>
      <Metric label={tr('MCP calls')} value={formatAppNumber(summary.totals.calls)} detail={tr('Selected range')} />
      <Metric label={tr('MCP failures')} value={formatAppNumber(summary.totals.failure+summary.totals.timeout)} detail={formatAppNumber(summary.totals.timeout)+' '+tr('timed out')} />
      <Metric label={tr('Failure rate')} value={summary.totals.calls ? (summary.totals.errorRate*100).toFixed(1)+'%' : '—'} detail={tr('Includes timeouts')} />
      <Metric label={tr('Active tasks')} value={String(health?.activeTasks ?? '—')} detail={tr('Running now')}/>
      <Metric label={tr('Pending subagents')} value={String(health?.pendingSubagents ?? '—')} detail={tr('Current queue')}/>
      <Metric label={tr('Failed subagents')} value={String(health?.failedSubagents ?? '—')} detail={tr('Failures and timeouts in range')}/>
      <Metric label={tr('Finalizer incidents')} value={String(health?.finalizerFailures ?? '—')} detail={tr('Recorded failures and interruptions')}/>
      <Metric label={tr('Browser bridge')} value={tr(browser)} detail={tr('Optional extension')}/>
    </section>
    <section className="panel">
      <header className="panel-title"><div><span className="eyebrow">{tr('HISTORY')}</span><h2>{tr('Daily tool calls')}</h2></div><span className="diagnostics-utc-note">{tr('UTC')}</span></header>
      {summary.daily.length === 1 ? <p className="inline-empty">{summary.daily[0].date} · {formatAppNumber(summary.daily[0].calls)} {tr('calls')} · {formatMs(summary.daily[0].averageDurationMs)} {tr('average')}</p> : summary.daily.length ? <div className="diagnostics-bars" role="img" aria-label={tr('Daily tool call counts')}>{summary.daily.map((point) => <div key={point.date} className="diagnostics-bar" title={`${point.date}: ${point.calls} calls · ${formatMs(point.averageDurationMs)} avg`}><i style={{ height: `${Math.max(4, Math.round((point.calls / maxDaily) * 100))}%` }} /><span>{point.date.slice(5)}</span></div>)}</div> : <div className="inline-empty">{tr('No tool calls recorded in this range.')}</div>}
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
  useEffect(()=>{if(!copied)return; const timer=window.setTimeout(()=>setCopied(false),1500);return ()=>window.clearTimeout(timer);},[copied]);
  const copy = async () => { try { await navigator.clipboard.writeText(copySummary(event)); setCopied(true); } catch { setCopied(false); } };
  const download = () => downloadDiagnostics(exportEventsJson([event]),'chatcmd-diagnostic-'+(/^[a-z0-9-]+$/i.test(event.eventId)?event.eventId:'event')+'.json');
  return <aside className="diagnostics-details" aria-label={tr('Diagnostic details')}>
    <header><div><span className={`diagnostics-severity ${event.severity}`}>{event.severity}</span><strong>{event.category ?? event.operation}</strong></div><button className="button secondary" type="button" onClick={onClose}>{tr('Close')}</button></header>
    <dl>
      <Detail label={tr('Event ID')} value={event.eventId} />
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

function Detail({ label, value }: { label: string; value: ReactNode }) {
  return <><dt>{label}</dt><dd>{value}</dd></>;
}

function Metric({ label, value, detail }: { label: string; value: string; detail: string }) {
  return <article className="metric-card"><span className="metric-icon"><Gauge /></span><div><span>{label}</span><strong>{value}</strong><small>{detail}</small></div></article>;
}
