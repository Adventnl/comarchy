import type { RepositorySettings, SessionStatus } from '../types/workspace';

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
