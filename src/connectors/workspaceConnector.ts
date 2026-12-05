import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Config, LiveState, Worktree } from '../shared/types/workspace';

export const workspaceConnector = {
  load: () =>
    invoke<Config>('workspace_load'),
  save: (config: Config) =>
    invoke<void>('workspace_save', { config }),
  repositoryRoot: (path: string) =>
    invoke<string>('repository_root', { path }),
  worktrees: (cwd: string, includeDirty: boolean) =>
    invoke<Worktree[]>('checkout_worktrees', { cwd, includeDirty }),
  prepareAgentCheckout: (repository: string, cwd: string, name: string) =>
    invoke<string>('prepare_agent_checkout', { repository, cwd, name }),
  removeWorktree: (cwd: string, path: string, confirmed: boolean, force: boolean) =>
    invoke<void>('checkout_worktree_remove', { cwd, path, confirmed, force }),
  createWorktree: (cwd: string, path: string, branch: string, base: string | null) =>
    invoke<Worktree>('checkout_worktree_create', { cwd, path, branch, base }),
  onSessionState: (receive: (event: { id: string; state: LiveState; running: boolean }) => void) =>
    listen<{ id: string; state: LiveState; running: boolean }>('session-state', ({ payload }) => receive(payload)),
  onFocus: (receive: (id: string) => void) =>
    listen<string>('focus-session', ({ payload }) => receive(payload)),
  onError: (receive: (error: string) => void) =>
    listen<string>('workspace-error', ({ payload }) => receive(payload)),
};
