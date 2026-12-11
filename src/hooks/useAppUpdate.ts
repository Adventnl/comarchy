import { useEffect, useRef, useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';

const checkInterval = 60 * 60 * 1000;

export function useAppUpdate() {
  const [version, setVersion] = useState<string>();
  const [updating, setUpdating] = useState(false);
  const [error, setError] = useState('');
  const busy = useRef(false);

  useEffect(() => {
    if (!/Mac/.test(navigator.platform)) return;
    let active = true;
    async function check() {
      if (busy.current) return;
      try {
        const next = await desktopConnector.checkAppUpdate();
        if (active && !busy.current) setVersion(next ?? undefined);
      } catch {
        // Keep any update already found while GitHub is unreachable.
      }
    }
    void check();
    const timer = window.setInterval(() => void check(), checkInterval);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  async function update() {
    if (!version || busy.current) return;
    busy.current = true;
    setError('');
    try {
      const confirmed = await desktopConnector.confirm(
        `Update to Comarchy ${version}? Comarchy will restart and close running terminals.`,
        { title: 'Update Comarchy', okLabel: 'Update', cancelLabel: 'Cancel' },
      );
      if (!confirmed) return;
      setUpdating(true);
      await desktopConnector.installAppUpdate(version);
    } catch (cause) {
      setError(String(cause));
      setUpdating(false);
    } finally {
      busy.current = false;
    }
  }

  return { version, updating, error, update };
}
