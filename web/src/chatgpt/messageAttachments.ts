export type ChatGptMessageAttachments = {
  pluginName?: string;
  projectFolder?: string;
};

/**
 * The task's already-bound folder (persisted structured from the trusted
 * desktop UI selection) always wins over a per-message attachment. The
 * attached folder is used only while the task has none.
 */
export function authoritativeProjectFolder(taskProjectFolder?: string | null, attachedProjectFolder?: string | null): string {
  return taskProjectFolder?.trim() || attachedProjectFolder?.trim() || '';
}

export function prepareChatGptMessage(content: string, attachments: ChatGptMessageAttachments) {
  const message = content.trim();
  const pluginName = attachments.pluginName?.trim();
  const projectFolder = attachments.projectFolder?.trim();
  const context: string[] = [];
  if (pluginName) context.push(`plugin @${pluginName}`);
  if (projectFolder) context.push(`Thư mục dự án: ${projectFolder}`);
  return context.length ? `${context.join('\n')}\n\nyêu cầu: ${message}` : message;
}
