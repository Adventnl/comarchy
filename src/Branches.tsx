import { invoke } from '@tauri-apps/api/core';
import { ask } from '@tauri-apps/plugin-dialog';
import { writeText } from '@tauri-apps/plugin-clipboard-manager';
import { ArrowDown, ArrowUp, Copy, GitMerge, RefreshCw, Search } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { watchCheckout } from './checkout';
import type { Session } from './model';

interface Branch {
  name: string;
  current: boolean;
  local: boolean;
  remote: boolean;
  checkout: string | null;
  ahead: number | null;
  behind: number | null;
}

interface BranchPage {
  current: string | null;
  base: string | null;
  against: string | null;
  branches: Branch[];
  nextOffset: number | null;
}

interface PullRequest {
  number: number;
  url: string;
  state: string;
}

export function Branches({ session, agentBusy, onSwitch, visible }: {
  session: Session;
  agentBusy: boolean;
  visible: boolean;
  onSwitch: (name: string, checkout: string | null) => Promise<void>;
}) {
  const [page, setPage] = useState<BranchPage>();
  const [query, setQuery] = useState('');
  const [offset, setOffset] = useState(0);
  const [revision, setRevision] = useState(0);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<'fetch' | 'switch' | 'merge'>();
  const [loadError, setLoadError] = useState('');
  const [actionError, setActionError] = useState('');
  const [result, setResult] = useState<PullRequest>();
  const [copied, setCopied] = useState(false);
  const action = useRef(false);

  const refresh = useCallback(() => {
    setOffset(0);
    setRevision((previous) => previous + 1);
  }, []);
  const cwd = session.cwd;
  useEffect(() => { if (visible) return watchCheckout(cwd, refresh); }, [cwd, visible, refresh]);
  useEffect(() => {
    if (!visible) return;
    let active = true;
    setLoading(true);
    const timer = window.setTimeout(() => {
      void invoke<BranchPage>('checkout_branches', { cwd, query: query.trim(), offset })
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

  async function run(kind: NonNullable<typeof busy>, work: () => Promise<void>) {
    if (action.current) return;
    action.current = true;
    setBusy(kind);
    setActionError('');
    try {
      await work();
      refresh();
    } catch (reason) {
      setActionError(String(reason));
    } finally {
      action.current = false;
      setBusy(undefined);
    }
  }

  const { current, base } = page ?? {};
  const canMerge = !!current && !!base && ![base, 'main', 'master'].includes(current);
  const merge = () => run('merge', async () => {
    if (!canMerge || agentBusy) return;
    const confirmed = await ask(
      `Commit all unignored changes on ${current}, push to origin, and merge a pull request into ${base}?`,
      { title: 'PR & Merge', kind: 'warning', okLabel: 'PR & Merge', cancelLabel: 'Cancel' },
    );
    if (!confirmed) return;
    setResult(undefined);
    setCopied(false);
    setResult(await invoke<PullRequest>('checkout_pr_merge', { cwd, branch: current, base, name: session.name }));
  });

  return <div className="checkout-view" aria-busy={loading || !!busy}>
    <div className="checkout-toolbar">
      <label className="checkout-search"><Search /><input aria-label="Search branches" placeholder="Search branches"
        value={query} onChange={(event) => { setQuery(event.target.value); setOffset(0); setPage(undefined); }} /></label>
      <button type="button" disabled={!!busy} onClick={() => void run('fetch', () => invoke('checkout_fetch_branches', { cwd }))}>
        <RefreshCw /> {busy === 'fetch' ? 'Fetching…' : 'Fetch'}
      </button>
      <button type="button" className="primary" disabled={!!busy || !canMerge || agentBusy}
        title={agentBusy ? 'Wait for the Codex turn to finish' : canMerge ? `Open and merge a PR into ${base}` : 'Select a feature branch'}
        onClick={() => void merge()}><GitMerge /> {busy === 'merge' ? 'Publishing…' : 'PR & Merge'}</button>
    </div>
    {(actionError || loadError) && <div className="checkout-note checkout-failure" role="alert">{actionError || loadError}</div>}
    {result && <div className="checkout-toolbar branch-result" role="status">
      <span>{result.state === 'MERGED' ? 'Merged' : 'Merge pending'} · PR #{result.number}</span>
      <button type="button" title={result.url} onClick={() => {
        void writeText(result.url).then(() => setCopied(true)).catch((reason) => setActionError(String(reason)));
      }}><Copy /> {copied ? 'Copied' : 'Copy link'}</button>
    </div>}
    <div className="branch-list">
      {loading && !page && <div className="checkout-note" role="status">Loading branches…</div>}
      {page?.against && <div className="checkout-note">Compared with <code>{page.against}</code></div>}
      {page && page.branches.length > 0 && <table className="branch-table">
        <thead><tr><th scope="col">Branch</th><th scope="col"><ArrowDown /> Behind</th><th scope="col"><ArrowUp /> Ahead</th><th scope="col" aria-label="Actions" /></tr></thead>
        <tbody>{page.branches.map((branch) => <tr key={branch.name} data-current={branch.current}>
          <th scope="row">
            <code title={branch.name}>{branch.name}</code>
            <div className="branch-labels">
              {branch.current && <span>Current</span>}
              {branch.name === base && <span>Default</span>}
              {!branch.local && <span>Origin</span>}
            </div>
          </th>
          <td>{branch.behind ?? '—'}</td><td>{branch.ahead ?? '—'}</td>
          <td>{!branch.current && <button type="button" aria-label={`Switch to ${branch.name}`}
            title={branch.checkout ?? `Switch to ${branch.name}`} disabled={!!busy || agentBusy}
            onClick={() => void run('switch', async () => { await onSwitch(branch.name, branch.checkout); setResult(undefined); })}>Switch</button>}</td>
        </tr>)}</tbody>
      </table>}
      {page && !page.branches.length && <div className="checkout-note">No matching branches.</div>}
      {page?.nextOffset != null && <button type="button" className="branch-more" disabled={loading}
        onClick={() => setOffset(page.nextOffset!)}>Load more</button>}
    </div>
  </div>;
}
