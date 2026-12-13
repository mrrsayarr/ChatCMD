import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { api, type RunPage, type DiagnosticRun } from '../api';
import { tr } from '../i18n';
import { Loading } from '../components';

const fields = { parentTaskId:'Parent task',childTaskId:'Child task',workerId:'Worker',executionMode:'Execution mode',category:'Error category' };
const stages:Record<string,string> = {
  picker_failed:'Connected app verification failed',
  picker_confirmed:'App chip matched configured ID and prompt submitted',
  parent_created:'Parent created', child_reserved:'Child reserved', browser_queued:'Browser fallback queued',
  browser_tab_assigned:'Browser tab reported', dispatch_recorded:'Dispatch recorded', worker_claimed:'Worker claimed',
  awaiting_mcp_sync:'Browser answer awaiting MCP sync', mcp_synced:'MCP synchronization acknowledged',
  finalization_pending:'Final evidence waiting for verification', finalizer_received:'MCP finalizer recorded',
  browser_final:'Browser report recovered',parent_wait_returned:'Parent wait returned on this turn',
};
export function BrowserEvidence({run}:{run:DiagnosticRun}) {
  if(run.executionMode!=='extensionFallback') return null;
  const latest = [...run.events].reverse().find(e=>['picker_confirmed','picker_failed','browser_tab_assigned'].includes(e.stage));
  // Tab and chip receipts can have the same timestamp. Match the attempt ID
  // instead of relying on the sort order of two unrelated event hashes.
  const confirmed = latest?.stage==='picker_confirmed' || Boolean(latest?.stage==='browser_tab_assigned'
    && latest.requestId && run.events.some(e=>e.stage==='picker_confirmed' && e.requestId===latest.requestId));
  const sync = run.events.some(e=>e.stage==='mcp_synced');
  const configured = run.connectedAppConfigured;
  return <>
    <span>{tr('App ID binding')} · {tr(configured==null?'Unknown':configured?'Configured':'Not Configured')}</span>
    <span>{tr('App chip match')} · {tr(confirmed?'Confirmed':'Unconfirmed')}</span>
    <span>{tr('Browser submission')} · {tr(confirmed?'Confirmed':'Unconfirmed')}</span>
    <span>{tr('MCP synchronization')} · {tr(sync?'Acknowledged':'Unconfirmed')}</span>
  </>;
}
export function DiagnosticsTimeline({range,revision}:{range:{fromMs:number;toMs:number};revision:number}) {
  const [filters,setFilters]=useState<Record<string,string>>({});
  const [page,setPage]=useState(1);
  const [data,setData]=useState<RunPage>();
  const [error,setError]=useState(false);
  useEffect(()=>{
    const controller=new AbortController();
    const signal=controller.signal;
    setError(false);
    setData(undefined);
    void api.diagnosticsTimeline({...filters,fromMs:String(range.fromMs),toMs:String(range.toMs),page:String(page),pageSize:'10'},signal)
      .then(value=>{if(!signal.aborted)setData(value);})
      .catch(()=>{if(!signal.aborted)setError(true);});
    return ()=>controller.abort();
  },[range,filters,page,revision]);
  return <section className="panel diag-runs">
    <header className="panel-title"><div><span className="eyebrow">{tr('CORRELATION')}</span><h2>{tr('Subagent timeline')}</h2></div></header>
    <p className="diagnostics-utc-note">{tr('Runs reserved within the selected UTC dates. A returned parent wait does not prove the parent resumed work.')}</p>
    <form className="diagnostics-filter-grid" onSubmit={e=>{
      e.preventDefault();
      const query:Record<string,string>={};
      new FormData(e.currentTarget).forEach((v,k)=>{if(String(v).trim())query[k]=String(v).trim();});
      setPage(1);setFilters(query);
    }}>
      {Object.entries(fields).map(([name,label])=><label key={name}>{tr(label)}
        {name==='executionMode'?<select name={name}><option value="">{tr('All')}</option>
          {['extensionFallback','samplingTools','samplingText'].map(v=><option key={v}>{v}</option>)}</select>
          :<input name={name} maxLength={256} placeholder={name==='category'?'AUTHORIZATION':tr('Exact ID')} />}
      </label>)}
      <button className="button secondary">{tr('Apply filters')}</button>
    </form>
    {error?<p role="alert">{tr('Timeline unavailable. Refresh to retry.')}</p>:!data?<Loading label={tr('Loading timeline')} />:
      !data.items.length?<div className="inline-empty">{tr('No runs match these filters.')}</div>:
      data.items.map(run=><details key={run.subagentId} className="diag-run">
        <summary><strong>{run.status}</strong> · {run.executionMode ?? tr('Unknown')} · <code>{run.subagentId}</code></summary>
        <div className="diag-run-meta">
          <Link to={'/tasks/'+encodeURIComponent(run.parentTaskId)}>{tr('Parent')} · {run.parentTaskId}</Link>
          {run.childTaskId && <Link to={'/tasks/'+encodeURIComponent(run.childTaskId)}>{tr('Child')} · {run.childTaskId}</Link>}
          <span>{tr('Parent turn')} · {run.parentTurnId}</span>
          <span>{tr('Worker')} · {run.workerId ?? tr('Unknown')} · {tr('Attempt')} {run.attempt}</span>
          <BrowserEvidence run={run}/>
        </div>
        <ol>{run.events.map((event,i)=><li key={i}>
          <time>{new Date(event.atMs).toISOString()}</time>
          <div><strong>{tr(stages[event.stage] ?? event.stage.replaceAll('_',' '))}</strong>
          {event.tabId!=null && <span> · {tr('Tab')} {event.tabId}</span>}
          <code>{[event.tool,event.category,event.errorCode].filter(Boolean).join(' · ')}</code>
          <small>{[event.turnId,event.requestId].filter(Boolean).join(' / ')}</small></div>
        </li>)}</ol>
        {run.truncated && <p>{tr('Showing the first 250 recorded stages.')}</p>}
      </details>)}
    {data && <footer className="diagnostics-pagination">
      <button className="button secondary" disabled={page<=1} onClick={()=>setPage(page-1)}>{tr('Previous')}</button>
      <span>{data.total} {tr('runs')} · {page} / {Math.max(1,Math.ceil(data.total/data.pageSize))}</span>
      <button className="button secondary" disabled={page*data.pageSize>=data.total} onClick={()=>setPage(page+1)}>{tr('Next')}</button>
    </footer>}
  </section>;
}
