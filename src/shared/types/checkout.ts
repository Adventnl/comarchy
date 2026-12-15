export interface Change {
  path: string;
  oldPath: string | null;
  staged: string | null;
  unstaged: string | null;
  conflict: boolean;
  untracked: boolean;
}

export interface CheckoutStatus {
  pendingMainMerge: boolean;
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  locked: boolean;
  unborn: boolean;
  changes: Change[];
  unpublished?: string[];
  truncated: boolean;
}

export interface FileEntry {
  name: string;
  path: string;
  directory: boolean;
  symlink: boolean;
}

export interface TreeReply {
  entries: FileEntry[];
  truncated: boolean;
}

export interface TextReply {
  text: string;
  truncated: boolean;
  editable?: boolean;
}

export type GitAction =
  | { kind: 'stage' | 'unstage'; path: string; oldPath: string | null }
  | { kind: 'stageAll' | 'unstageAll' | 'fetch' | 'push' | 'history' | 'branches' }
  | { kind: 'pull' | 'stashPop'; confirmed: true }
  | { kind: 'stash'; message: string; confirmed: true }
  | { kind: 'discard'; path: string; untracked: boolean; confirmed: true }
  | { kind: 'diff'; path: string; oldPath: string | null; staged: boolean; untracked: boolean }
  | { kind: 'commit'; message: string }
  | { kind: 'generateCommitMessage'; all: boolean }
  | { kind: 'prMergeMain'; message: string; ai: boolean }
  | { kind: 'createBranch' | 'compare'; branch: string };

export interface Branch {
  name: string;
  current: boolean;
  local: boolean;
  remote: boolean;
  checkout: string | null;
  ahead: number | null;
  behind: number | null;
}

export interface BranchPage {
  current: string | null;
  base: string | null;
  against: string | null;
  branches: Branch[];
  nextOffset: number | null;
}

export interface PullRequest {
  number: number;
  url: string;
  state: string;
  cleanupError: string | null;
}
