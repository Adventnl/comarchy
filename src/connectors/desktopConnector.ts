import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager';
import { ask, open, save } from '@tauri-apps/plugin-dialog';

export const desktopConnector = {
  confirm: ask,
  choose: open,
  chooseSavePath: save,
  readClipboard: readText,
  writeClipboard: writeText,
};
