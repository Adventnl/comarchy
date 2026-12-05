import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager';
import { ask, open, save } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';

export const desktopConnector = {
  confirm: ask,
  closeWindow: () => getCurrentWindow().close(),
  choose: open,
  chooseSavePath: save,
  readClipboard: readText,
  writeClipboard: writeText,
};
