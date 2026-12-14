import { useBranches } from '../../hooks/useBranches';
import { ArrowDown, ArrowUp, Copy, GitMerge, RefreshCw, Search } from 'lucide-react';
import { GitConsole } from './GitConsole';
import type { Session } from '../../shared/types/workspace';

export function Branches({ session, agentBusy, onSwitch, visible }: {
  session: Session;
  agentBusy: boolean;
  visible: boolean;
  onSwitch: (name: string, checkout: string | null, onProgress: (line: string) => void) => Promise<boolean>;
}) {
  const { page, query, search, loadMore, loading, busy, output, dismissOutput, error, result, copied, copy, fetch, base, canMerge, merge, switchBranch } =
    useBranches(session.cwd, session.name, visible, agentBusy, onSwitch);

  return <div className="checkout-view" aria-busy={loading || !!busy}>
    <div className="checkout-toolbar">
      <label className="checkout-search"><Search /><input aria-label="Search branches" placeholder="Search branches"
        value={query} onChange={(event) => search(event.target.value)} /></label>
      <button type="button" aria-busy={busy === 'fetch'} disabled={!!busy} onClick={() => void fetch()}>
        <RefreshCw /> {busy === 'fetch' ? 'Fetching…' : 'Fetch'}
      </button>
      <button type="button" className="primary" disabled={!!busy || !canMerge || agentBusy}
        title={agentBusy ? 'Wait for the Codex turn to finish' : canMerge ? `Open and merge a PR into ${base}` : 'Select a feature branch'}
        onClick={() => void merge()}><GitMerge /> {busy === 'merge' ? 'Publishing…' : 'PR & Merge'}</button>
    </div>
    {error && <div className="checkout-note checkout-failure" role="alert">{error}</div>}
    {result?.cleanupError && <div className="checkout-note checkout-failure" role="alert">Branch cleanup failed. {result.cleanupError}</div>}
    {result && <div className="checkout-toolbar branch-result motion-reveal" role="status">
      <span>{result.state === 'MERGED' ? 'Merged' : 'Merge pending'} · PR #{result.number}</span>
      <button type="button" title={result.url} onClick={() => void copy(result.url)}><Copy /> {copied ? 'Copied' : 'Copy link'}</button>
    </div>}
    <div className="checkout-console-layout" data-console={!!output}>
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
              onClick={() => void switchBranch(branch.name, branch.checkout)}>Switch</button>}</td>
          </tr>)}</tbody>
        </table>}
        {page && !page.branches.length && <div className="checkout-note">No matching branches.</div>}
        {page?.nextOffset != null && <button type="button" className="branch-more" disabled={loading}
          onClick={loadMore}>Load more</button>}
      </div>
      {output && <GitConsole key={output.startedAt} output={output} onDismiss={dismissOutput} />}
    </div>
  </div>;
}
