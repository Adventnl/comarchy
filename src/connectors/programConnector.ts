import { invoke } from '@tauri-apps/api/core';

export interface ProgramSnapshot {
  token: string;
  revision: number;
  command: string;
  running: boolean;
  result: string | null;
  failed: boolean;
  truncated: boolean;
  log: { stderr: boolean; text: string }[];
}

export const programConnector = {
  start: (id: string, command: string) => invoke<ProgramSnapshot>('start_program', { id, command }),
  read: (id: string, previous: ProgramSnapshot | null) =>
    invoke<ProgramSnapshot | null>('read_program', { id, token: previous?.token, revision: previous?.revision }),
  stop: (id: string) => invoke<void>('stop_program', { id }),
};
