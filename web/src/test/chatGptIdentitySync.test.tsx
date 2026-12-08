import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { recoverChatGptIdentity, chatGptExtensionStatus, dispatchChatGptRequest } from '../chatgptBridge';
import { ChatGptTaskCard, ChatGptTaskComposer } from '../chatgpt/ChatGptConversation';
import type { ChatGptBridge } from '../types';

vi.mock('../chatgptBridge', async (importOriginal) => ({
  ...await importOriginal<typeof import('../chatgptBridge')>(),
  recoverChatGptIdentity: vi.fn(),
  chatGptExtensionStatus: vi.fn(),
  dispatchChatGptRequest: vi.fn(),
}));
vi.mock('../chatgpt/ChatGptMessageQueue', () => ({ ChatGptMessageQueuePanel: () => null }));

const missingIdentity: ChatGptBridge = {
  taskId: 'task-a', conversationId: null, conversationUrl: null, model: 'Auto',
  activeStatus: 'completed', taskStatus: 'completed',
  latestRequestId: 'request-a', latestSubmittedContent: 'xin chào',
};
const syncedIdentity: ChatGptBridge = {
  ...missingIdentity,
  conversationId: 'conversation-a',
  conversationUrl: 'https://chatgpt.com/g/g-p-test/c/conversation-a',
};
const provisionalIdentity: ChatGptBridge = {
  ...missingIdentity,
  conversationId: 'local-chatgpt:temporary',
  conversationUrl: 'https://chatgpt.com/c/local-chatgpt%3Atemporary',
};
const syncedWithProject: ChatGptBridge = {
  ...syncedIdentity,
  projectFolder: 'D:\\DEV\\chosen-project',
};
const alternateProject = {
  id: 'project-b', name: 'Project B', path: 'D:\\DEV\\project-b', createdAtUtc: '2026-01-01T00:00:00Z',
};

async function attachAlternateProject() {
  fireEvent.click(screen.getByRole('button', { name: 'Attach project' }));
  fireEvent.click(await screen.findByRole('button', { name: /Project B/ }));
}

beforeEach(() => {
  vi.mocked(recoverChatGptIdentity).mockReset();
  vi.mocked(chatGptExtensionStatus).mockReset().mockResolvedValue({
    ready: true, chatGptTabOpen: true, conversationTabOpen: true, conversationReady: true,
  });
});
afterEach(() => vi.restoreAllMocks());

describe('ChatGPT identity synchronization', () => {
  it('recovers a completed conversation still bound to a local-chatgpt URL', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValueOnce(provisionalIdentity).mockResolvedValue(syncedIdentity);
    vi.mocked(recoverChatGptIdentity).mockResolvedValue({ nonce: 'n', ok: true, recovered: true });
    render(<ChatGptTaskComposer taskId="task-a" />);
    await waitFor(() => expect(recoverChatGptIdentity).toHaveBeenCalledWith('request-a', 'xin chào'));
    await waitFor(() => expect(chatGptExtensionStatus).toHaveBeenCalledWith(syncedIdentity.conversationUrl));
  });
  it('shows the actual API rejection instead of silently spinning', async () => {
    const load = vi.spyOn(api, 'chatGptBridge').mockResolvedValue(missingIdentity);
    vi.mocked(recoverChatGptIdentity).mockRejectedValue(new Error('the ChatGPT extension cannot access this management endpoint'));
    render(<ChatGptTaskComposer taskId="task-a" />);
    expect(await screen.findByRole('alert')).toHaveTextContent('the ChatGPT extension cannot access this management endpoint');
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2));
    expect(recoverChatGptIdentity).toHaveBeenCalledWith('request-a', 'xin chào');
  });

  it('surfaces unsuccessful recovery reasons even when extension transport succeeded', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(missingIdentity);
    vi.mocked(recoverChatGptIdentity).mockResolvedValue({ nonce: 'n', ok: true, recovered: false, reason: 'ambiguous_match' });
    render(<ChatGptTaskComposer taskId="task-a" />);
    expect(await screen.findByRole('alert')).toHaveTextContent('ambiguous_match');
  });

  it('rereads the backend after a recovery error and unlocks a concurrently synced conversation', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValueOnce(missingIdentity).mockResolvedValue(syncedIdentity);
    vi.mocked(recoverChatGptIdentity).mockRejectedValue(new Error('extension response timed out'));
    render(<ChatGptTaskComposer taskId="task-a" />);
    expect(await screen.findByRole('textbox')).toBeEnabled();
    await waitFor(() => expect(chatGptExtensionStatus).toHaveBeenCalledWith(syncedIdentity.conversationUrl));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows the authoritative task project folder at the start of the composer', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(syncedWithProject);
    const { container } = render(<ChatGptTaskComposer taskId="task-a" />);
    expect(await screen.findByText(/Project folder: D:\\DEV\\chosen-project/)).toBeVisible();
    const form = container.querySelector('form.chatgpt-composer');
    expect(form?.firstElementChild?.textContent).toContain('Project folder: D:\\DEV\\chosen-project');
  });

  it('sends the authoritative folder in the message text and as structured payload', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(syncedWithProject);
    vi.mocked(dispatchChatGptRequest).mockResolvedValue(undefined);
    const sent = {
      id: 'request-b', taskId: 'task-a', turnId: 'turn-b', agentId: 'agent-a', model: 'Auto',
      userContent: 'hello', submittedContent: 'hello', status: 'running',
    };
    vi.spyOn(api, 'sendChatGptMessage').mockResolvedValue(sent);
    vi.spyOn(api, 'chatGptRequest').mockResolvedValue(sent);
    render(<ChatGptTaskComposer taskId="task-a" />);
    const input = await screen.findByRole('textbox');
    fireEvent.change(input, { target: { value: 'hello' } });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.sendChatGptMessage).toHaveBeenCalledWith('task-a', {
      model: 'Auto',
      content: 'Thư mục dự án: D:\\DEV\\chosen-project\n\nyêu cầu: hello',
      projectFolder: 'D:\\DEV\\chosen-project',
    }));
  });

  it('disables alternate project selection when the task is already bound to a folder', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(syncedWithProject);
    vi.spyOn(api, 'workspaceProjects').mockResolvedValue([alternateProject]);
    render(<ChatGptTaskComposer taskId="task-a" />);
    expect(await screen.findByText(/Project folder: D:\\DEV\\chosen-project/)).toBeVisible();
    const attach = screen.getByRole('button', { name: 'Attach project' });
    expect(attach).toBeDisabled();
    expect(attach.getAttribute('title')).toContain('D:\\DEV\\chosen-project');
    fireEvent.click(attach);
    await waitFor(() => expect(screen.queryByRole('button', { name: /Project B/ })).not.toBeInTheDocument());
    expect(screen.queryByText(/D:\\DEV\\project-b/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Queue another message' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Send immediate message' })).toBeEnabled();
  });

  it('blocks queueing while an unbound project is only attached, until it is removed', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(syncedIdentity);
    vi.spyOn(api, 'workspaceProjects').mockResolvedValue([alternateProject]);
    render(<ChatGptTaskComposer taskId="task-a" />);
    await screen.findByRole('textbox');
    await attachAlternateProject();
    expect(await screen.findByText(/D:\\DEV\\project-b/)).toBeVisible();
    const queued = screen.getByRole('button', { name: 'Queue another message' });
    const immediate = screen.getByRole('button', { name: 'Send immediate message' });
    expect(queued).toBeDisabled();
    expect(immediate).toBeDisabled();
    expect(queued.getAttribute('title')).toContain('remove it before queueing');
    expect(screen.getByRole('button', { name: 'Attach project' })).toBeEnabled();
    fireEvent.click(screen.getByRole('button', { name: 'Remove attached project' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Queue another message' })).toBeEnabled());
    expect(screen.getByRole('button', { name: 'Send immediate message' })).toBeEnabled();
  });

  it('sends an attached folder directly as text and structured payload while unbound', async () => {
    vi.spyOn(api, 'chatGptBridge').mockResolvedValue(syncedIdentity);
    vi.spyOn(api, 'workspaceProjects').mockResolvedValue([alternateProject]);
    vi.mocked(dispatchChatGptRequest).mockResolvedValue(undefined);
    const sent = {
      id: 'request-c', taskId: 'task-a', turnId: 'turn-c', agentId: 'agent-a', model: 'Auto',
      userContent: 'hello', submittedContent: 'hello', status: 'running',
    };
    vi.spyOn(api, 'sendChatGptMessage').mockResolvedValue(sent);
    vi.spyOn(api, 'chatGptRequest').mockResolvedValue(sent);
    render(<ChatGptTaskComposer taskId="task-a" />);
    await screen.findByRole('textbox');
    await attachAlternateProject();
    expect(await screen.findByText(/D:\\DEV\\project-b/)).toBeVisible();
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'hello' } });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Send' })).toBeEnabled());
    fireEvent.click(screen.getByRole('button', { name: 'Send' }));
    await waitFor(() => expect(api.sendChatGptMessage).toHaveBeenCalledWith('task-a', {
      model: 'Auto',
      content: 'Thư mục dự án: D:\\DEV\\project-b\n\nyêu cầu: hello',
      projectFolder: 'D:\\DEV\\project-b',
    }));
  });

  it('updates the sidebar link when identity arrives after initial render', async () => {
    vi.useFakeTimers();
    const load = vi.spyOn(api, 'chatGptBridge').mockResolvedValueOnce(missingIdentity).mockResolvedValue(syncedIdentity);
    const { unmount } = render(<ChatGptTaskCard taskId="task-a" />);
    await act(async () => { await Promise.resolve(); });
    expect(screen.queryByRole('link')).not.toBeInTheDocument();
    await act(async () => { await vi.advanceTimersByTimeAsync(2_000); });
    expect(screen.getByRole('link')).toHaveAttribute('href', syncedIdentity.conversationUrl);
    expect(load).toHaveBeenCalledTimes(2);
    await act(async () => { await vi.advanceTimersByTimeAsync(4_000); });
    expect(load).toHaveBeenCalledTimes(2);
    unmount();
  });
});
