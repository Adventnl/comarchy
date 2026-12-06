import { Channel, invoke } from '@tauri-apps/api/core';
import type { LaunchMode } from '../shared/types/workspace';

export const terminalConnector = {
  attach: (id: string, token: string, receive: (data: ArrayBuffer) => void) =>
    invoke<void>('attach_terminal', { id, token, onData: new Channel<ArrayBuffer>(receive) }),
  stop: (id: string, protectPrompt = false, stopProgram = false) =>
    invoke<boolean>('stop_terminal', { id, protectPrompt, stopProgram }),
  start: (id: string, token: string, mode: LaunchMode, threadId: string | null, fork: boolean, rows: number, cols: number, receive: (data: ArrayBuffer) => void) =>
    invoke<void>('start_terminal', { id, token, mode, threadId, fork, rows, cols, onData: new Channel<ArrayBuffer>(receive) }),
  foreground: (token: string) =>
    invoke<boolean>('terminal_foreground', { token }),
  write: (token: string, data: string) =>
    invoke<void>('write_terminal', { token, data }),
  resize: (token: string, rows: number, cols: number) =>
    invoke<void>('resize_terminal', { token, rows, cols }),
};
