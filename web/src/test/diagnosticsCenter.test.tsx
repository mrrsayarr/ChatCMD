import { BrowserEvidence } from '../pages/DiagnosticsTimeline';
import { act, render, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { TelemetryEvent } from '../api';
import { explain } from '../pages/DiagnosticEvidence';
import { copySummary, exportEventsJson } from '../pages/diagnosticsData';
import { useDiagnosticUpdates } from '../pages/useDiagnosticUpdates';

const socket = vi.hoisted(()=>({connection:'online',emit:(_event:{type:string})=>{}}));
vi.mock('../realtime',()=>({useRealtime:(fn:typeof socket.emit)=>{socket.emit=fn;return socket.connection;}}));
const event:TelemetryEvent={
  eventId:'diag-1',occurredAt:'2026-01-01T00:00:00Z',occurredAtMs:1767225600000,
  kind:'diagnostic',severity:'warning',component:'runtime',operation:'subagent_reservation',
  errorCode:'reservation_failed',category:'SUBAGENT_STARTUP',outcome:'failed',origin:'server',provenance:'measured',
};

describe('Diagnostics Center',()=>{
  afterEach(()=>{vi.useRealTimers();socket.connection='online';});
  it('keeps chip evidence scoped to the latest attempt and independent of MCP sync',()=>{
    const base={subagentId:'child',parentTaskId:'parent',childTaskId:'task-child',parentTurnId:'turn',
      workerId:null,status:'pending',executionMode:'extensionFallback',attempt:0,truncated:false};
    const events=[
      {stage:'picker_confirmed',atMs:10,requestId:'child:1'},
      {stage:'browser_tab_assigned',atMs:10,requestId:'child:1'},
    ];
    const view=render(<BrowserEvidence run={{...base,events}}/>);
    expect(view.getByText('App chip match · Confirmed')).toBeTruthy();
    expect(view.getByText('MCP synchronization · Unconfirmed')).toBeTruthy();
    view.rerender(<BrowserEvidence run={{...base,events:[...events,
      {stage:'browser_tab_assigned',atMs:20,requestId:'child:2'}]}}/>);
    expect(view.getByText('App chip match · Unconfirmed')).toBeTruthy();
    view.unmount();
  });
  it('distinguishes a missing tool turn from a browser callback',()=>{
    const [subsystem,,action]=explain({...event,errorCode:'user_message_sync_required',component:'mcp'});
    expect(subsystem).toBe('MCP turn synchronization');
    expect(action).toContain('taskId');
    expect(action).toContain('turnId');
  });
  it('separates unclaimed work, transport, process start and browser timeouts',()=>{
    const cases = [
      ['subagent_unclaimed_timeout','Worker startup'],
      ['spawn_failed','Command startup'],
      ['stale_task_without_turn','Task startup'],
      ['mcp_transport_error','MCP transport'],
      ['browser_fallback_timeout','Browser fallback'],
    ];
    for(const [errorCode,expected] of cases)expect(explain({...event,errorCode})[0]).toBe(expected);
  });
  it('omits payloads, private paths, links and untrusted identifiers from export and copy',()=>{
    const unsafe={...event,details:{password:'fixture-password',cookie:'fake-cookie',argv:['private body']},
      message:'Authorization: Bearer fake-secret https://invalid.example/mcp/fake-link C:/private/file',
      requestId:'cookie=unsafe',turnId:'private body',agentId:'synthetic-password',taskId:'task-42'};
    for(const output of [copySummary(unsafe),exportEventsJson([unsafe])]) {
      expect(output).toContain('task-42');
      expect(output).not.toMatch(/private|password|cookie|bearer|secret|https|fake-link|argv/i);
    }
    const parsed=JSON.parse(exportEventsJson([unsafe]));
    expect(parsed.events[0].occurredAt).toBe('2026-01-01T00:00:00.000Z');
    expect(parsed.events[0]).not.toHaveProperty('details');
  });
  it('separates a generic reservation failure from a confirmed snapshot and unknown causes',()=>{
    expect(explain(event)[0]).toBe('Subagent registration');
    expect(explain({...event,errorCode:'SQLITE_BUSY_SNAPSHOT'})[0]).toBe('SQLite');
    expect(explain({...event,errorCode:'storage_error'})[1]).toContain('No confirmed cause');
    expect(explain({...event,errorCode:'finalizer_timeout'})[2]).toContain('late finalizer');
    expect(explain({...event,errorCode:'policy_denied'})[3]).toContain('Do not retry');
  });
  it('coalesces activity, refreshes on reconnect, and releases outstanding timers on unmount',()=>{
    vi.useFakeTimers();
    const hook=renderHook(()=>useDiagnosticUpdates());
    act(()=>{for(let i=0;i<100;i++)socket.emit({type:'subagent.status'});});
    expect(vi.getTimerCount()).toBe(1);
    act(()=>vi.advanceTimersByTime(5000));
    expect(hook.result.current.activity).toBe(1);
    expect(hook.result.current.stale).toBe(true);
    socket.connection='reconnecting';hook.rerender();
    socket.connection='online';hook.rerender();
    expect(hook.result.current.revision).toBe(1);
    expect(hook.result.current.stale).toBe(false);
    act(()=>socket.emit({type:'tool_result'}));
    hook.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
