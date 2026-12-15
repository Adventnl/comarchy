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
  plainFolder?: boolean;
  lastOpenedAt?: number | null;
  historyPaths: string[];
  settings: RepositorySettings;
}

export interface Workspace {
  id: string;
  name: string;
  repositories: Repository[];
}

export interface CloneOutput {
  url: string;
  startedAt: number;
  lastOutputAt: number;
  lines: string[];
  result?: { type: 'success'; path: string } | { type: 'error'; message: string };
}

export interface WorkspaceFolder {
  path: string;
  plainFolder: boolean;
}

export interface Session {
  id: string;
  workspaceId: string;
  repoId: string;
  cwd: string;
  name: string;
  threadId: string | null;
}

export const COMARCHY_AGENT_ID = 'comarchy-agent';

export interface Preferences {
  codexPath: string;
  gitMessageModel: string;
  gitMessageEffort: 'none' | 'low' | 'medium' | 'high' | 'xhigh' | 'max';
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
  revision: number;
  workspaces: Workspace[];
  sessions: Session[];
  activeWorkspace: string;
  layout: 'wide' | 'tall' | 'tabs';
  sidebarHidden: boolean;
  split: Record<string, number[]>;
  preferences: Preferences;
}

export type SessionStatus =
  | 'working' | 'needsApproval' | 'needsInput' | 'finished'
  | 'idle' | 'error' | 'disconnected' | 'unknown';

export interface CodexQuestionRequest {
  token: string;
  questions: {
    id: string;
    question: string;
    isOther: boolean;
    isSecret: boolean;
    options: { label: string; description: string }[] | null;
  }[];
}

export interface LiveState {
  status: SessionStatus;
  threadId: string | null;
  savedThreadId: string | null;
  turnId: string | null;
  message: string | null;
  canCompose: boolean;
  questionRequests?: CodexQuestionRequest[];
  running?: boolean;
}

export type LaunchMode = 'codex' | 'shell' | 'setup';
export type Tab = 'Terminal' | 'Explorer' | 'Source Control' | 'Branches' | 'Output';

export interface CleanupProgress {
  id: string;
  name: string | null;
  completed: number;
  total: number;
  deleting: boolean;
  error: string | null;
}

export interface LaunchRequest {
  mode: LaunchMode;
  threadId: string | null;
  fork: boolean;
  key: string;
  attach?: boolean;
}

export interface Presentation {
  revision: number;
  focused: string | null;
  maximized: string | null;
  views: Record<string, Tab>;
}

export interface TerminalSnapshot {
  id: string;
  token: string;
  mode: LaunchMode;
  running: boolean;
  state: LiveState;
}

export interface Worktree {
  path: string;
  branch: string | null;
  dirty: boolean | null;
  bare: boolean;
  locked: boolean;
}

export interface HistoryThread {
  id: string;
  cwd: string;
  name: string | null;
  preview: string;
  createdAt: number;
  updatedAt: number;
}

export type ShutdownStatus =
  | { phase: 'off' | 'preparing' | 'blocked' | 'requested' }
  | { phase: 'waiting'; active: number }
  | { phase: 'countdown'; seconds: number }
  | { phase: 'failed'; message: string };

export interface RepositoryCleanup {
  id: string;
  name: string;
  path: string;
  output: string;
  error: string | null;
}
