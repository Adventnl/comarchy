import { useEffect, useRef, useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';

type Phase = 'idle' | 'starting' | 'recording' | 'transcribing';

export function useTerminalDictation() {
  const active = useRef<{ token: string; started: Promise<void>; stopping: boolean }>(null);
  const [phase, setPhase] = useState<Phase>('idle');
  const [error, setError] = useState('');

  useEffect(() => () => {
    const recording = active.current;
    active.current = null;
    if (recording) void desktopConnector.cancelDictation(recording.token).catch(() => undefined);
  }, []);

  async function toggle(insert: (text: string) => void) {
    const recording = active.current;
    if (recording) {
      if (recording.stopping) return;
      recording.stopping = true;
      setPhase('transcribing');
      try {
        await recording.started;
        if (active.current !== recording) return;
        const text = await desktopConnector.stopDictation(recording.token);
        if (active.current !== recording) return;
        if (text) insert(text);
        else setError('No speech detected. Try recording again.');
      } catch (cause) {
        if (active.current === recording) setError(String(cause));
      } finally {
        if (active.current === recording) {
          active.current = null;
          setPhase('idle');
        }
      }
      return;
    }

    const token = crypto.randomUUID();
    const started = desktopConnector.startDictation(token);
    const next = { token, started, stopping: false };
    active.current = next;
    setError('');
    setPhase('starting');
    try {
      await started;
      if (active.current !== next) {
        await desktopConnector.cancelDictation(token);
      } else if (!next.stopping) {
        setPhase('recording');
      }
    } catch (cause) {
      if (active.current === next) {
        setError(String(cause));
        setPhase('idle');
        active.current = null;
      }
    }
  }

  return { toggle, phase, error };
}
