import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { ShutdownStatus } from '../shared/types/workspace';
import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager';
import { ask, open, save } from '@tauri-apps/plugin-dialog';

export const desktopConnector = {
  confirm: ask,
  setKeepAwake: (enabled: boolean) => invoke<void>('set_keep_awake', { enabled }),
  onKeepAwakeError: (receive: (message: string) => void) =>
    listen<string>('keep-awake-error', ({ payload }) => receive(payload)),
  shutdownStatus: () => invoke<ShutdownStatus>('shutdown_status'),
  setShutdownWhenIdle: (enabled: boolean) => invoke<void>('set_shutdown_when_idle', { enabled }),
  onShutdownStatus: (receive: (status: ShutdownStatus) => void) =>
    listen<ShutdownStatus>('shutdown-status', ({ payload }) => receive(payload)),
  choose: open,
  chooseSavePath: save,
  startDictation: (token: string) => invoke<void>('start_dictation', { token }),
  stopDictation: (token: string) => invoke<string>('stop_dictation', { token }),
  cancelDictation: (token: string) => invoke<void>('cancel_dictation', { token }),
  clipboardHasImage: () => invoke<boolean>("clipboard_has_image"),
  readClipboard: readText,
  writeClipboard: writeText,
};
