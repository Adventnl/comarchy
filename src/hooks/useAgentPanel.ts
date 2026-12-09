import { useEffect, useState } from 'react';
import { codexConnector } from '../connectors/codexConnector';
import { desktopConnector } from '../connectors/desktopConnector';
import { terminalConnector } from '../connectors/terminalConnector';
import { COMARCHY_AGENT_ID, type LaunchRequest, type LiveState } from '../shared/types/workspace';

export function useAgentPanel(open: boolean, request: LaunchRequest | undefined,
  live: LiveState | undefined, onStart: () => void, onLaunchSettled: (message?: string) => void) {
  const [ready, setReady] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const active = !!request && live?.running !== false;

  useEffect(() => {
    if (open && !request && !busy) onStart();
  }, [open, request, busy, onStart]);

  async function stop() {
    setBusy(true);
    setError('');
    try {
      const stopped = live?.status !== 'unknown' && await terminalConnector.stop(COMARCHY_AGENT_ID, true);
      if (!stopped && await desktopConnector.confirm('Stop Comarchy Agent and interrupt any running work?', {
        title: 'Comarchy Agent', kind: 'warning', okLabel: 'Stop', cancelLabel: 'Cancel',
      })) await terminalConnector.stop(COMARCHY_AGENT_ID);
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }

  async function connect(rows: number, cols: number, receive: (data: ArrayBuffer) => void) {
    if (!request) return;
    setError('');
    try {
      if (request.attach) {
        await terminalConnector.attach(COMARCHY_AGENT_ID, request.key, receive);
        if (active) await terminalConnector.resize(request.key, rows, cols).catch(() => undefined);
      } else {
        await terminalConnector.start(COMARCHY_AGENT_ID, request.key, 'codex', null, false, rows, cols, receive);
      }
      setReady(request.key);
      onLaunchSettled();
    } catch (reason) {
      onLaunchSettled(String(reason));
      throw reason;
    }
  }

  return {
    active, busy, error, starting: active && ready !== request?.key, stop, connect,
    report: setError,
    send: (text: string, threadId: string) => codexConnector.send(COMARCHY_AGENT_ID, text, threadId),
    clipboard: { hasImage: desktopConnector.clipboardHasImage, read: desktopConnector.readClipboard, write: desktopConnector.writeClipboard },
    write: (data: string) => active && request ? terminalConnector.write(request.key, data) : Promise.resolve(),
    resize: (rows: number, cols: number) => active && request ? terminalConnector.resize(request.key, rows, cols) : Promise.resolve(),
  };
}
