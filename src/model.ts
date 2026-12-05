export interface RepositorySettings {
  setupProgram: string;
  setupArgs: string[];
  environment: Record<string, string>;
  envFiles: string[];
  port: number | null;
}

export interface Repository {
  id: string;
  name: string;
  path: string;
  expanded: boolean;
  historyPaths: string[];
  settings: RepositorySettings;
}

export interface Workspace {
  id: string;
  name: string;
  repositories: Repository[];
}

export interface Session {
  id: string;
  workspaceId: string;
  repoId: string;
  cwd: string;
  name: string;
  threadId: string | null;
}

export interface Preferences {
  codexPath: string;
  structured: boolean;
  optionIsMeta: boolean;
  multilineKey: 'native' | 'shift' | 'option';
  notifyApproval: boolean;
  notifyInput: boolean;
  notifyFinished: boolean;
  notifyError: boolean;
  notifyDisconnected: boolean;
}

export interface Config {
  workspaces: Workspace[];
  sessions: Session[];
  activeWorkspace: string;
  layout: 'wide' | 'tall';
  sidebarHidden: boolean;
  split: Record<string, number[]>;
  preferences: Preferences;
}

export type SessionStatus =
  | 'working' | 'needsApproval' | 'needsInput' | 'finished'
  | 'idle' | 'error' | 'disconnected' | 'unknown';

export interface LiveState {
  status: SessionStatus;
  threadId: string | null;
  turnId: string | null;
  message: string | null;
  canCompose: boolean;
  running?: boolean;
}

export type LaunchMode = 'codex' | 'shell' | 'setup';
export type Tab = 'Terminal' | 'Explorer' | 'Source Control' | 'Branches';

export interface LaunchRequest {
  mode: LaunchMode;
  threadId: string | null;
  fork: boolean;
  key: string;
}

export interface Worktree {
  path: string;
  branch: string | null;
  dirty: boolean | null;
  bare: boolean;
  locked: string | boolean | null;
}

export interface HistoryThread {
  id: string;
  cwd: string;
  name: string | null;
  preview: string;
  createdAt: number;
  updatedAt: number;
}

export const blankSettings: RepositorySettings = {
  setupProgram: '',
  setupArgs: [],
  environment: {},
  envFiles: [],
  port: null,
};

export const statusLabel: Record<SessionStatus, string> = {
  idle: 'Idle',
  working: 'Working',
  needsApproval: 'Needs approval',
  needsInput: 'Needs input',
  finished: 'Turn finished',
  error: 'Error',
  disconnected: 'Disconnected',
  unknown: 'Unknown',
};

export function fileName(path: string) {
  return path.split(/[/\\]/).filter(Boolean).at(-1) ?? path;
}
