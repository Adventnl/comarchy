import { useEffect, useRef, useState } from 'react';
import { programConnector } from '../connectors/programConnector';
import type { ProgramSnapshot } from '../connectors/programConnector';

export function useProgramOutput(id: string, visible: boolean) {
  const [snapshot, setSnapshot] = useState<ProgramSnapshot | null>(null);
  const [readError, setReadError] = useState('');
  const [actionError, setActionError] = useState('');
  const [pending, setPending] = useState<'start' | 'stop'>();
  const [refresh, setRefresh] = useState(0);
  const busy = useRef(false);

  useEffect(() => {
    if (!visible) return;
    let current = true;
    let timer = 0;
    let previous: ProgramSnapshot | null = null;
    async function read() {
      try {
        const next = await programConnector.read(id, previous);
        if (!current) return;
        setReadError('');
        if (next) {
          previous = next;
          setSnapshot(next);
        }
        if (previous?.running) timer = window.setTimeout(read, 250);
      } catch (reason) {
        if (!current) return;
        setReadError(String(reason));
        timer = window.setTimeout(read, 1000);
      }
    }
    void read();
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [id, visible, refresh]);

  async function change(action: 'start' | 'stop', command = '') {
    if (busy.current) return;
    busy.current = true;
    setPending(action);
    setActionError('');
    try {
      if (action === 'start') setSnapshot(await programConnector.start(id, command));
      else await programConnector.stop(id);
      setRefresh((value) => value + 1);
    } catch (reason) {
      setActionError(String(reason));
    } finally {
      busy.current = false;
      setPending(undefined);
    }
  }

  return { snapshot, error: actionError || readError, pending, change };
}
