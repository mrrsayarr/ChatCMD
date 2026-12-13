import { useCallback, useEffect, useRef, useState } from 'react';
import { useRealtime } from '../realtime';

// Coalesce existing socket events. Only refresh active pages while visible.
// Older aggregates stay explicitly marked stale until refreshed by the user.
export function useDiagnosticUpdates() {
  const [revision,setRevision]=useState(0);
  const [activity,setActivity]=useState(0);
  const [stale,setStale]=useState(false);
  const timer=useRef<number | undefined>(undefined);
  const dirty=useRef(false);
  const schedule=useCallback(()=>{
    dirty.current=true;
    if (document.hidden || timer.current!=null) return;
    timer.current=window.setTimeout(()=>{
      timer.current=undefined;
      if(document.hidden)return;
      dirty.current=false;
      setActivity(n=>n+1);
      setStale(true);
    },5000);
  },[]);
  const connection=useRealtime(event=>{
    if (/^(subagent\.|task\.|tool[_.]|status$|approval\.)/.test(event.type)) schedule();
  });
  const refresh=useCallback(()=>{
    window.clearTimeout(timer.current);
    timer.current=undefined;
    dirty.current=false;
    setRevision(n=>n+1);
    setStale(false);
  },[]);
  const previous=useRef(connection);
  useEffect(()=>{
    if(connection==='online' && previous.current!=='online') refresh();
    previous.current=connection;
  },[connection,refresh]);
  useEffect(()=>{
    const resume=()=>{if(dirty.current && !document.hidden)schedule();};
    document.addEventListener('visibilitychange',resume);
    return ()=>{window.clearTimeout(timer.current);timer.current=undefined;document.removeEventListener('visibilitychange',resume);};
  },[schedule]);
  return {connection,revision,activity,stale,refresh};
}
