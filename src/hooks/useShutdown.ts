import { useEffect, useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';
import type { ShutdownStatus } from '../shared/types/workspace';

export function useShutdown(available: boolean, onError: (message: string) => void) {
  const [status, setStatus] = useState<ShutdownStatus>();
  const [pending, setPending] = useState(false);

  useEffect(() => {
    if (!available) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let received = false;
    function show(next: ShutdownStatus) {
      if (disposed) return;
      setStatus(next);
      if (next.phase === 'failed') onError(next.message);
    }
    void (async () => {
      const stop = await desktopConnector.onShutdownStatus((next) => {
        received = true;
        show(next);
      });
      if (disposed) {
        stop();
        return;
      }
      unlisten = stop;
      const initial = await desktopConnector.shutdownStatus();
      if (!received) show(initial);
    })().catch((error) => { if (!disposed) onError(String(error)); });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [available, onError]);

  async function toggle() {
    if (!status || pending || status.phase === 'requested') return;
    const enabled = status.phase === 'off' || status.phase === 'failed';
    setPending(true);
    try {
      if (status.phase === 'failed') onError('');
      await desktopConnector.setShutdownWhenIdle(enabled);
    } catch (error) {
      onError(String(error));
    } finally {
      setPending(false);
    }
  }

  return { status, pending, toggle };
}
