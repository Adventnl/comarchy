import { useEffect, useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { TreeReply } from '../shared/types/checkout';

export function useCheckoutTree(cwd: string, directory: string, showHidden: boolean, showIgnored: boolean, revision: number) {
  const [result, setResult] = useState<TreeReply>();
  const [error, setError] = useState('');
  const refresh = useRef<() => void>(() => {});

  useEffect(() => {
    let current = true;
    let reading = false;
    let pending = false;
    async function read() {
      pending = true;
      if (reading) return;
      reading = true;
      while (pending && current) {
        pending = false;
        try {
          const data = await checkoutConnector.tree(cwd, directory, showHidden, showIgnored);
          if (current) { setResult(data); setError(''); }
        } catch (reason) {
          if (current) setError(String(reason));
        }
      }
      reading = false;
    }

    refresh.current = () => { void read(); };
    return () => { current = false; };
  }, [cwd, directory, showHidden, showIgnored]);

  useEffect(() => { refresh.current(); }, [cwd, directory, showHidden, showIgnored, revision]);

  return { result, error };
}
