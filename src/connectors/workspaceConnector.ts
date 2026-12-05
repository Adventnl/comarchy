import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Config, LiveState, WorkspaceFolder, Worktree } from '../shared/types/workspace';

export const workspaceConnector = {
  load: () =>
    invoke<Config>('workspace_load'),
  save: (config: Config) =>
    invoke<void>('workspace_save', { config }),
  openFolder: (path: string) =>
    invoke<WorkspaceFolder>('workspace_folder', { path }),
  cloneRepository: (url: string, parent: string) =>
    invoke<WorkspaceFolder>('workspace_clone', { url, parent }),
  worktrees: (cwd: string, includeDirty: boolean) =>
    invoke<Worktree[]>('checkout_worktrees', { cwd, includeDirty }),
  removeWorktree: (cwd: string, path: string, confirmed: boolean, force: boolean) =>
    invoke<void>('checkout_worktree_remove', { cwd, path, confirmed, force }),
  createWorktree: (cwd: string, path: string, branch: string, base: string | null) =>
    invoke<Worktree>('checkout_worktree_create', { cwd, path, branch, base }),
  onSessionState: (receive: (event: { id: string; state: LiveState; running: boolean }) => void) =>
    listen<{ id: string; state: LiveState; running: boolean }>('session-state', ({ payload }) => receive(payload)),
  onFocus: (receive: (id: string) => void) =>
    listen<string>('focus-session', ({ payload }) => receive(payload)),
};
