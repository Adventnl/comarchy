import { useEffect, useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';

const supported = /Mac|Win/.test(navigator.platform);
const preference = 'comarchy.keepAwake';

export function useKeepAwake() {
  const [initial] = useState(() => localStorage.getItem(preference) !== 'off');
  const [enabled, setEnabled] = useState(initial);
  const [pending, setPending] = useState(supported);
  const [error, setError] = useState('');

  useEffect(() => {
    if (!supported) return;
    const listener = desktopConnector.onKeepAwakeError((message) => {
      setEnabled(false);
      setError(message);
    });
    void listener.catch((reason) => setError(String(reason)));
    void desktopConnector.setKeepAwake(initial).catch((reason) => {
      setEnabled(false);
      setError(String(reason));
    }).finally(() => setPending(false));
    return () => { void listener.then((unlisten) => unlisten(), () => undefined); };
  }, [initial]);

  async function toggle() {
    const next = !enabled;
    setPending(true);
    setError('');
    try {
      await desktopConnector.setKeepAwake(next);
      localStorage.setItem(preference, next ? 'on' : 'off');
      setEnabled(next);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setPending(false);
    }
  }

  return { supported, enabled, pending, error, toggle };
}
