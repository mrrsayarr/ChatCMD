import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { dispatchSubagentFallback } from '../chatgptBridge';
import { ChatGptBridgeTimeoutError } from '../chatgpt/bridgeErrors';

const request = { connectedApp: 'OpenCode', connectedAppId: 'connector_fixture', subagentId: 'child', childTaskId: 'task-child', submittedContent: 'Read one file', attempt: 1 };
beforeEach(() => { vi.useFakeTimers(); vi.spyOn(window, 'postMessage').mockImplementation((msg) => {
    if (msg.action === 'diagnostics-status') window.dispatchEvent(new MessageEvent('message', {
      source: window, data: { type: 'chatcmd-chatgpt-extension-response', nonce: msg.nonce, ok: true, connectedAppRoutingProtocol: 2 },
    }));
  }); });
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

it('real bridge timeout is typed as unknown acknowledgement, not execution failure', async () => {
  const pending = dispatchSubagentFallback(request).catch((error: unknown) => error);
  await vi.advanceTimersByTimeAsync(5_001);
  const error = await pending;
  expect(error).toBeInstanceOf(ChatGptBridgeTimeoutError);
  expect((error as ChatGptBridgeTimeoutError).code).toBe('bridge_ack_timeout');
});

it('only the matching admission ACK resolves the requested child', async () => {
  let resolved = false;
  const pending = dispatchSubagentFallback(request).then(() => { resolved = true; });
  await Promise.resolve();
  const command = vi.mocked(window.postMessage).mock.calls[1][0] as { nonce: string };
  const ack = (nonce: string) => window.dispatchEvent(new MessageEvent('message', {
    source: window, data: { type: 'chatcmd-chatgpt-extension-response', nonce, ok: true, accepted: true },
  }));
  ack('another-child');
  await Promise.resolve();
  expect(resolved).toBe(false);
  ack(command.nonce);
  await pending;
  expect(resolved).toBe(true);
  await vi.advanceTimersByTimeAsync(5_001);
});

it('does not deliver child content to an older extension', async () => {
  vi.mocked(window.postMessage).mockImplementationOnce(msg => {
    window.dispatchEvent(new MessageEvent('message', {
      source: window, data: { type: 'chatcmd-chatgpt-extension-response', nonce: msg.nonce, ok: true },
    }));
  });
  await expect(dispatchSubagentFallback(request)).rejects.toThrow('CHATCMD_APP_BRIDGE_OUTDATED');
  expect(window.postMessage).toHaveBeenCalledTimes(1);
  expect(vi.mocked(window.postMessage).mock.calls[0][0]).not.toHaveProperty('submittedContent');
});

it('never derives the app from a textual mention or child name', async () => {
  await expect(dispatchSubagentFallback({...request, connectedApp: undefined, submittedContent: '@OpenCode'}))
    .rejects.toThrow('CHATCMD_APP_NOT_CONFIGURED');
  expect(window.postMessage).not.toHaveBeenCalled();
});

it.each([undefined, 'connector_openai_browser', 'invalid/path'])(
  'blocks missing or non-MCP app binding %s before posting any message', async connectedAppId => {
    await expect(dispatchSubagentFallback({...request, connectedAppId})).rejects.toThrow('CHATCMD_APP_NOT_CONFIGURED');
    expect(window.postMessage).not.toHaveBeenCalled();
  },
);
