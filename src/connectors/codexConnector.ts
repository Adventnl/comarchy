import { invoke } from '@tauri-apps/api/core';
import type { HistoryPage } from '../shared/types/history';
import type { HistoryThread } from '../shared/types/workspace';

export const codexConnector = {
  canResume: (id: string, threadId: string) =>
    invoke<boolean>('codex_can_resume', { id, threadId }),
  history: (cwds: string[], search: string | null, cursor: string | null) =>
    invoke<HistoryPage>('codex_history', { cwds, search, cursor }),
  inspect: (threadId: string) =>
    invoke<HistoryThread>('codex_inspect', { threadId }),
  answer: (id: string, token: string, answers: Record<string, string>) =>
    invoke<void>('codex_answer', { id, token, answers }),
  send: (id: string, text: string, expectedThreadId: string) =>
    invoke<void>('codex_send', { id, text, expectedThreadId }),
};
