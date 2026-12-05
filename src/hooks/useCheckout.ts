import { useCallback, useEffect, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { watchCheckout } from '../services/checkoutService';
import type { CheckoutStatus } from '../shared/types/checkout';

export function useCheckout(cwd: string) {
  const [snapshot, setSnapshot] = useState<CheckoutStatus>();
  const [error, setError] = useState('');
  const [watchError, setWatchError] = useState('');
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision((current) => current + 1), []);
  useEffect(() => watchCheckout(cwd, refresh, setWatchError), [cwd, refresh]);
  useEffect(() => {
    let current = true;
    void checkoutConnector.status(cwd).then((status) => {
      if (!current) return;
      setSnapshot(status);
      setError('');
    }).catch((reason) => { if (current) setError(String(reason)); });
    return () => { current = false; };
  }, [cwd, revision]);
  return { snapshot, error: error || watchError, refresh, revision };
}

