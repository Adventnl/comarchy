import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CleanupProgress, Config, LiveState, Presentation, RepositoryCleanup, Tab, TerminalSnapshot, WorkspaceFolder, Worktree } from '../shared/types/workspace';

export const workspaceConnector = {
  load: () =>
    invoke<Config>('workspace_load'),
  save: (config: Config) =>
    invoke<Config>('workspace_save', { config }),
  cleanRepositories: (workspaceId: string, ids: string[], onProgress: (progress: CleanupProgress) => void, previews?: RepositoryCleanup[]) =>
    invoke<RepositoryCleanup[]>('workspace_clean_repositories', { workspaceId, ids, previews, onProgress: new Channel(onProgress) }),
  terminals: () => invoke<TerminalSnapshot[]>('workspace_terminals'),
  onChange: (receive: (config: Config) => void) =>
    listen<Config>('workspace-changed', ({ payload }) => receive(payload)),
  onTerminalStarted: (receive: (terminal: TerminalSnapshot) => void) =>
    listen<TerminalSnapshot>('terminal-started', ({ payload }) => receive(payload)),
  presentation: () => invoke<Presentation>('workspace_presentation'),
  onPresentation: (receive: (event: { id: string; action: string; tab: Tab | null; revision: number }) => void) =>
    listen<{ id: string; action: string; tab: Tab | null; revision: number }>('session-presentation', ({ payload }) => receive(payload)),
  openFolder: (path: string) =>
    invoke<WorkspaceFolder>('workspace_folder', { path }),
  cloneRepository: (url: string, parent: string, onProgress: (line: string) => void) =>
    invoke<WorkspaceFolder>('workspace_clone', { url, parent, onProgress: new Channel(onProgress) }),
  worktrees: (cwd: string, includeDirty: boolean) =>
    invoke<Worktree[]>('checkout_worktrees', { cwd, includeDirty }),
  removeWorktree: (cwd: string, path: string, confirmed: boolean, force: boolean) =>
    invoke<void>('checkout_worktree_remove', { cwd, path, confirmed, force }),
  createWorktree: (cwd: string, path: string, branch: string, base: string | null) =>
    invoke<Worktree>('checkout_worktree_create', { cwd, path, branch, base }),
  onSessionState: (receive: (event: { id: string; token: string; state: LiveState; running: boolean }) => void) =>
    listen<{ id: string; token: string; state: LiveState; running: boolean }>('session-state', ({ payload }) => receive(payload)),
  onFocus: (receive: (id: string) => void) =>
    listen<string>('focus-session', ({ payload }) => receive(payload)),
};
