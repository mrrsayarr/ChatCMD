import { describe, expect, it } from 'vitest';
import { authoritativeProjectFolder, prepareChatGptMessage } from './messageAttachments';

describe('prepareChatGptMessage', () => {
  it('sends the raw trimmed message when nothing is attached', () => {
    expect(prepareChatGptMessage('  Xin chào  ', {})).toBe('Xin chào');
  });

  it('adds only the selected plugin', () => {
    expect(prepareChatGptMessage('Làm việc này', { pluginName: 'rust_test' }))
      .toBe('plugin @rust_test\n\nyêu cầu: Làm việc này');
  });

  it('adds only the selected project folder', () => {
    expect(prepareChatGptMessage('Làm việc này', { projectFolder: ' D:\\DEV\\CmdGPT ' }))
      .toBe('Thư mục dự án: D:\\DEV\\CmdGPT\n\nyêu cầu: Làm việc này');
  });

  it('adds plugin and project in the requested order', () => {
    expect(prepareChatGptMessage('Làm việc này', { pluginName: 'rust_test', projectFolder: 'D:\\DEV\\CmdGPT' }))
      .toBe('plugin @rust_test\nThư mục dự án: D:\\DEV\\CmdGPT\n\nyêu cầu: Làm việc này');
  });
});

describe('authoritativeProjectFolder', () => {
  it('keeps the bound task folder over a differing per-message attachment', () => {
    expect(authoritativeProjectFolder(' D:\\DEV\\bound ', 'D:\\DEV\\attached')).toBe('D:\\DEV\\bound');
    const message = prepareChatGptMessage('Làm việc này', {
      projectFolder: authoritativeProjectFolder('D:\\DEV\\bound', 'D:\\DEV\\attached'),
    });
    expect(message).toContain('Thư mục dự án: D:\\DEV\\bound');
    expect(message).not.toContain('D:\\DEV\\attached');
  });

  it('uses the attached folder only while the task has none', () => {
    expect(authoritativeProjectFolder('', ' D:\\DEV\\attached ')).toBe('D:\\DEV\\attached');
    expect(authoritativeProjectFolder(null, 'D:\\DEV\\attached')).toBe('D:\\DEV\\attached');
    expect(authoritativeProjectFolder(undefined, undefined)).toBe('');
  });
});
