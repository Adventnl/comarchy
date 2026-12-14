import { desktopConnector } from '../connectors/desktopConnector';
import { useCallback, useEffect, useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { useGitOutput } from './useGitOutput';
import { watchCheckout } from '../services/checkoutService';
import type { BranchPage, PullRequest } from '../shared/types/checkout';

export function useBranches(cwd: string, name: string, visible: boolean, agentBusy: boolean, onSwitch: (name: string, checkout: string | null, onProgress: (line: string) => void) => Promise<boolean>) {
  const [page, setPage] = useState<BranchPage>();
  const [query, setQuery] = useState('');
  const [offset, setOffset] = useState(0);
  const [revision, setRevision] = useState(0);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<'fetch' | 'switch' | 'merge'>();
  const [loadError, setLoadError] = useState('');
  const [watchError, setWatchError] = useState('');
  const { output, startOutput, dismissOutput } = useGitOutput();
  const [actionError, setActionError] = useState('');
  const [result, setResult] = useState<PullRequest>();
  const [copied, setCopied] = useState(false);
  const action = useRef(false);

  const refresh = useCallback(() => {
    setOffset(0);
    setRevision((previous) => previous + 1);
  }, []);
  useEffect(() => { if (visible) return watchCheckout(cwd, refresh, setWatchError); }, [cwd, visible, refresh]);
  useEffect(() => {
    if (!visible) return;
    let active = true;
    setLoading(true);
    const timer = window.setTimeout(() => {
      void checkoutConnector.branches(cwd, query.trim(), offset)
        .then((next) => {
          if (!active) return;
          setLoadError('');
          setPage((previous) => offset && previous
            ? { ...next, branches: [...previous.branches.slice(0, offset), ...next.branches] }
            : next);
        })
        .catch((reason) => { if (active) setLoadError(String(reason)); })
        .finally(() => { if (active) setLoading(false); });
    }, 120);
    return () => { active = false; window.clearTimeout(timer); };
  }, [cwd, query, offset, revision, visible]);

  async function run(kind: NonNullable<typeof busy>, work: (start: (label: string) => (line: string) => void) => Promise<void>) {
    if (action.current) return;
    action.current = true;
    setBusy(kind);
    setActionError('');
    let log: ReturnType<typeof startOutput> | undefined;
    try {
      await work((label) => {
        log = startOutput(label);
        return log.write;
      });
      log?.finish(true);
    } catch (reason) {
      if (log) log.finish(false, String(reason));
      else setActionError(String(reason));
    } finally {
      refresh();
      action.current = false;
      setBusy(undefined);
    }
  }

  const { current, base } = page ?? {};
  const canMerge = !!current && !!base && ![base, 'main', 'master'].includes(current);
  const merge = () => run('merge', async (start) => {
    if (!canMerge || agentBusy) return;
    const confirmed = await desktopConnector.confirm(
      `Commit all unignored changes on ${current}, push to origin, merge a pull request into ${base}, and delete the merged branch?`,
      { title: 'PR & Merge', kind: 'warning', okLabel: 'PR & Merge', cancelLabel: 'Cancel' },
    );
    if (!confirmed) return;
    setResult(undefined);
    setCopied(false);
    setResult(await checkoutConnector.mergeBranch(cwd, current, base, name, start('PR & Merge')));
  });

  function search(value: string) {
    setQuery(value);
    setOffset(0);
    setPage(undefined);
    setLoadError('');
  }

  async function copy(url: string) {
    try {
      await desktopConnector.writeClipboard(url);
      setCopied(true);
    } catch (reason) {
      setActionError(String(reason));
    }
  }

  const switchBranch = (branch: string, checkout: string | null) => run('switch', async (start) => {
    if (await onSwitch(branch, checkout, start('Switch branch'))) setResult(undefined);
    else dismissOutput();
  });

  return { page, query, search, loading, busy, output, dismissOutput, error: actionError || loadError || watchError, result, copied, copy, base, canMerge, merge, switchBranch,
    fetch: () => run('fetch', (start) => checkoutConnector.fetchBranches(cwd, start('Fetch branches'))),
    loadMore: () => { if (!loading && page?.nextOffset != null) setOffset(page.nextOffset); },
  };
}
