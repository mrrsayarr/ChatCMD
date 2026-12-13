import type { DiagnosticsHealth, TelemetryEvent } from '../api';
import { tr } from '../i18n';

type Guidance = [subsystem:string, possible:string, action:string, retry:string];
const guides: Record<string, Guidance> = {
  chatcmd_app_not_found: ['Connected apps', 'The configured app was absent from picker results.', 'Check the exact profile name in this ChatGPT account and workspace.', 'Only after the app is available.'],
  chatcmd_app_not_configured: ['Connected apps', 'No trusted ChatGPT app identity is bound to this MCP profile.', 'Check the installed ChatGPT app and the profile mapping in CHATCMD_MCP_APP_IDS.', 'Resolve the profile first.'],
  chatcmd_app_ambiguous: ['Connected apps', 'Several choices match this profile.', 'Resolve the duplicate name in the application picker.', 'Avoid guessing which connection to use.'],
  chatcmd_app_picker_unavailable: ['Connected apps', 'No supported picker appeared.', 'Check the signed-in account and the native @ menu in an empty composer.', 'Verify the picker first.'],
  chatcmd_app_unconfirmed: ['Connected apps', 'The editor, app identity or sent message could not be verified.', 'Inspect the draft, selected chip and last submitted message for this attempt.', 'Check for an existing submission before retrying.'],
  chatcmd_app_bridge_outdated: ['Browser bridge', 'The receiver cannot verify application selection.', 'Reload the matching extension and refresh ChatCMD and the child tab.', 'Reconcile the current attempt first.'],
  sqlite_busy_snapshot: ['SQLite', 'A concurrent commit can invalidate a read snapshot before a write.', 'Check writer contention and the transaction boundary. Confirm whether the reservation committed.', 'Only after checking the existing run.'],
  reservation_failed: ['Subagent registration', 'A constraint, lock or persistence error may have blocked reservation.', 'Check SQLite health and look for the same parent, turn and child before retrying.', 'Reuse the same request only after checking its state.'],
  subagent_unclaimed_timeout: ['Worker startup', 'No worker claimed the reserved attempt before its deadline.', 'Inspect the reservation, dispatch route and worker claim for this attempt.', 'Check whether another worker already claimed it.'],
  spawn_failed: ['Command startup', 'The command process could not start.', 'Check the authorized working directory, executable and PATH on this host.', 'Correct the launch error before retrying.'],
  mcp_transport_error: ['MCP transport', 'The client reported a transport failure.', 'Verify the listener and reconnect the authenticated profile. Check existing task and turn receipts.', 'Reconcile prior effects before sending a new call.'],
  browser_fallback_timeout: ['Browser fallback', 'The queued browser attempt exceeded its deadline.', 'Inspect tab assignment, bridge status and the last worker claim.', 'Check for a submitted prompt before retrying.'],
  user_message_sync_required: ['MCP turn synchronization', 'The current tool has no matching synchronized turn.', 'Use the taskId and turnId returned by agent_user_message for this exact message and agent.', 'Verify ownership and previous effects before resuming.'],
  conversation_identity_required: ['MCP identity', 'The client omitted a required conversation binding.', 'Restore the original authorized conversation or explicitly synchronize a new turn.', 'Never borrow another session.'],
  awaiting_mcp_sync: ['Browser fallback', 'A browser response can precede the MCP claim or the client may have skipped synchronization.', 'Check the child marker, task and turn. Wait for the current attempt or its bounded timeout.', 'Do not dispatch a second child.'],
  stale_task_without_turn: ['Task startup', 'The task became inactive before a turn was recorded.', 'Check dispatch, pending approvals and client connection before starting another task.', 'Check for earlier effects and obtain any required approval.'],
  finalizer_timeout: ['Finalization watchdog', 'A slow turn, dropped callback or disconnected client may explain inactivity.', 'Check the last activity, child leases and persisted report. A late finalizer can still arrive.', 'Avoid repeating the underlying work.'],
  unauthorized: ['MCP authentication', 'The agent may be disabled or its credentials may have changed.', 'Check the configured agent and reconnect through an authorized session. Never paste its access link.', 'Only after authorization.'],
  tool_not_found: ['MCP catalog', 'The host may have an outdated catalog or expose tools through Code Mode.', 'Refresh tools/list and check the exact registered name and enablement.', 'Inspect previous effects first.'],
  path_outside_workspace: ['Workspace policy', 'The requested path may resolve outside the bound folder.', 'Compare the canonical project and requested path. Keep the authorized root unchanged.', 'Only for a permitted path.'],
  extension_disconnected: ['Browser bridge', 'The extension may be absent, restarting or on another profile.', 'Check the bridge in Health checks and review the existing tab and attempt.', 'Reconcile before redispatch.'],
  subagent_lease_expired: ['Worker watchdog', 'The heartbeat may have stopped, the process restarted or the runtime limit elapsed.', 'Compare the worker ID, last heartbeat and hard deadline. Check for partial results.', 'Check for side effects before starting again.'],
  schema_validation_failed: ['MCP schema', 'Arguments or the client projection may differ from the advertised input schema.', 'Compare the call with tools/list, including required fields and nested variants.', 'Correct the input first.'],
  policy_denied: ['Authorization', 'An allowlist, approval or inherited scope may restrict the operation.', 'Check the agent, task mode and grant scope without broadening permissions.', 'Do not retry unchanged.'],
};
const aliases: Record<string,string> = {
  mcp_transport_failed:'mcp_transport_error',
  subagent_lease_lost:'subagent_lease_expired',workspace_denied:'path_outside_workspace',
  project_folder_required:'path_outside_workspace',mcp_authentication_failed:'unauthorized',
  mcp_schema_validation_failed:'schema_validation_failed',browser_extension_disconnected:'extension_disconnected',
  finalizer_missing:'finalizer_timeout',unknown_tool:'tool_not_found',
};
export function explain(event: TelemetryEvent): Guidance {
  const key = event.errorCode?.toLowerCase() ?? '';
  const message = event.message?.toLowerCase() ?? '';
  const match = message.includes('sub-agent task reservation failed') ? 'reservation_failed'
    : message.includes('before mcp user-message synchronization') ? 'awaiting_mcp_sync'
    : message.includes('finalizer was not received') ? 'finalizer_timeout'
    : message.includes('sqlite_busy_snapshot') ? 'sqlite_busy_snapshot' : key;
  return Object.hasOwn(guides, match) ? guides[match] : Object.hasOwn(aliases, match) ? guides[aliases[match]]
    : [event.component, 'No confirmed cause is available.', 'Compare the time, task, turn and request with the execution timeline.', 'Unknown. Check for side effects first.'];
}
export function Troubleshooting({event}:{event:TelemetryEvent}) {
  if (event.severity === 'info' && !event.errorCode) return null;
  const [system, possible, action, retry] = explain(event);
  return <div className="diagnostics-troubleshooting">
    <strong>{tr('Last recorded stage')} · {event.operation} / {event.outcome}</strong>
    <p>{tr('Subsystem')} · {system}</p>
    <p>{tr('Possible causes')} · {tr(possible)}</p>
    <p>{tr('Suggested next steps')} · {tr(action)}</p>
    <p>{tr('Retry guidance')} · {tr(retry)}</p>
  </div>;
}

export type BrowserCheck = {connected:boolean;tabOpen?:boolean};
export function HealthChecks({health,browser}:{health:DiagnosticsHealth;browser?:BrowserCheck}) {
  const rows = [
    ['HTTP listener',health.checks.http,health.version+' · '+health.platform],
    ['SQLite',health.checks.sqlite,health.sqliteVersion ?? 'Unknown'],
    ['Schema',health.checks.schema,(health.schemaVersion ?? '—')+' / '+health.expectedSchema],
    ['MCP endpoint',health.checks.mcp,'No authenticated handshake was attempted by this read-only check.'],
    ['Local tool catalog',health.checks.catalog,(health.catalogCount ?? '—')+' enabled tools in storage'],
    ['Extension',browser ? browser.connected?'Healthy':'Unavailable':'Unknown','Optional bridge response in this browser profile'],
    ['Authorized ChatGPT tab','Unknown', browser?.tabOpen === undefined?'No tab evidence':browser.tabOpen?'Tab detected. Authorization is unverified.':'No matching tab detected.'],
    ['Worker queue',health.checks.workers,(health.pendingSubagents ?? '—')+' pending now. A reservation does not prove startup.'],
    ['Finalizer incidents',health.checks.finalizers,(health.finalizerFailures ?? '—')+' recorded in range, including late recoveries'],
    ['Diagnostic storage',health.checks.storage,health.dropped+' queue drops since startup. Read probe only.'],
  ];
  return <section className="panel diag-health">
    <header className="panel-title"><h2>{tr('Health checks')}</h2><small>{new Date(health.checkedAtMs).toISOString()}</small></header>
    {rows.map(([label,status,detail])=><div className="diag-check" key={label}>
      <strong>{tr(label)}</strong><span data-state={status}>{tr(status)}</span><small>{tr(detail)}</small>
    </div>)}
  </section>;
}
