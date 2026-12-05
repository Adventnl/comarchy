import { useEffect, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { TreeReply } from '../shared/types/checkout';

export function useCheckoutTree(cwd: string, directory: string, showHidden: boolean, showIgnored: boolean, revision: number) {
  const [result, setResult] = useState<TreeReply>();
  const [error, setError] = useState('');

  useEffect(() => {
    let current = true;
    void checkoutConnector.tree(cwd, directory, showHidden, showIgnored)
      .then((data) => { if (current) { setResult(data); setError(''); } })
      .catch((reason) => { if (current) setError(String(reason)); });
    return () => { current = false; };
  }, [cwd, directory, showHidden, showIgnored, revision]);

  return { result, error };
}
