import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { formatToolOutput } from '../tasks/taskToolOutput';
import { setAppLanguage } from '../i18n';

describe('tool result envelope rendering', () => {
  beforeEach(() => setAppLanguage('en', false));
  afterEach(() => setAppLanguage('en', false));
  it('keeps the legacy fs_list array renderer unchanged', () => {
    const output = formatToolOutput('fs_list', [
      { path: 'D:/repo/src', name: 'src', entryType: 'directory', size: 0 },
    ]);

    expect(output).toContain('📁 D:/repo/src');
    expect(output).not.toContain('Còn dữ liệu');
  });

  it('surfaces v2 directory metadata, continuation, truncation, and content reference metadata', () => {
    const output = formatToolOutput('fs_list_v2', {
      schemaVersion: 1,
      data: {
        items: [{ path: 'D:/repo/a.rs', name: 'a.rs', entryType: 'file', size: 10 }],
        directoryVersion: 'sha256:directory-version',
        sort: 'filesystem',
      },
      page: { nextCursor: 'opaque-secret-cursor', hasMore: true },
      truncation: { truncated: true, reason: 'metadataBudget', returnedItems: 1 },
      contentRef: { id: 'artifact-1', mediaType: 'application/json' },
    });

    expect(output).toContain('📄 D:/repo/a.rs');
    expect(output).toContain('Sort order: Filesystem');
    expect(output).toContain('Directory version: sha256:directory-version');
    expect(output).toContain('More results are available on the next page.');
    expect(output).toContain('Results truncated: Metadata Budget');
    expect(output).toContain('Full content: artifact-1');
    expect(output).not.toContain('opaque-secret-cursor');
  });

  it('renders command identity and terminal facts without exposing argument values', () => {
    const output = formatToolOutput('command_run', {
      executionId: 'execution-1',
      command: { executable: 'cargo', argumentCount: 3, argumentsSha256: 'sha256:test' },
      cwd: 'D:/repo', terminalState: 'exited', exitCode: 7, elapsedMs: 42,
      stdout: 'PASS text is not authoritative', stderr: 'failure details',
    });

    expect(output).toContain('Command: cargo');
    expect(output).toContain('Exit code: 7');
    expect(output).toContain('Directory: D:/repo');
    expect(output).not.toContain('sha256:test');
  });

  it('formats tool output in Vietnamese when selected', () => {
    setAppLanguage('vi', false);
    expect(formatToolOutput('fs_find', [])).toBe('Không có kết quả.');
    expect(formatToolOutput('shell_list', [{ sessionId: 'session-1' }])).toContain('Phiên terminal');
  });

  it('uses English labels for artifact metadata by default', () => {
    const output = formatToolOutput('task_artifact_read', {
      artifact: { relativePath: 'report.txt', mediaType: 'text/plain', sizeBytes: 12 },
    });
    expect(output).toContain('Type: text/plain');
    expect(output).toContain('Size: 12');
    expect(output).not.toContain('Loại:');
    expect(output).not.toContain('Kích thước:');
  });
});
