import { ArrowDown, ArrowUp, GitBranch, Minus, Plus, RefreshCw, Sparkles, X } from 'lucide-react';
import { useSourceControl } from '../../hooks/useSourceControl';
import type { Change } from '../../shared/types/checkout';
import { checkoutFileName } from '../../shared/utils/files';
import { ChangeMark } from './ChangeMark';
import { CodeView } from './CodeView';
import { GitConsole } from './GitConsole';
import { FileIcon } from './FileIcon';
import { Presence } from '../motion/Presence';
import '../../shared/styles/checkout.css';

const groups = [
  { name: 'Staged', filter: (file: Change) => !!file.staged && !file.conflict, staged: true },
  { name: 'Changes', filter: (file: Change) => !!file.unstaged && !file.conflict, staged: false },
  { name: 'Untracked', filter: (file: Change) => file.untracked, staged: false },
  { name: 'Conflicts', filter: (file: Change) => file.conflict, staged: false },
];

export function SourceControl({ cwd }: { cwd: string }) {
  const { snapshot, refresh, statusError, message, setMessage, aiMerge, setAiMerge, output, dismissOutput, failure, busy, detail, setDetail, branches, branch, setBranch, newBranch, setNewBranch, mode, setMode, locked, run, confirm, menu } = useSourceControl(cwd);

  const onMain = snapshot?.branch === 'main';
  const prBranch = snapshot?.branch?.startsWith('comarchy/changes/');
  const hasChanges = !!(snapshot?.changes.length || snapshot?.truncated);
  const hasConflicts = snapshot?.changes.some((file) => file.conflict);
  const pendingMerge = !!snapshot?.pendingMainMerge;
  const hasStaged = !!snapshot?.changes.some((file) => file.staged);
  const prDisabled = locked || hasConflicts || (!pendingMerge
    && ((onMain && !hasChanges) || (hasChanges && !message.trim() && !aiMerge)));
  const submitPr = () => {
    if (prDisabled) return;
    void run({ kind: 'prMergeMain', message, ai: aiMerge }).then((success) => { if (success) setMessage(''); });
  };

  return <div className="checkout-view" aria-busy={busy}>
    <div className="checkout-toolbar">
      <span className="checkout-branch" title={snapshot?.upstream ?? undefined}><GitBranch /> <span>{snapshot?.branch ?? (snapshot?.detached ? 'Detached HEAD' : 'Branch')}</span></span>
      <span className="checkout-tracking" title={snapshot?.upstream ? `Ahead ${snapshot.ahead}, behind ${snapshot.behind} of ${snapshot.upstream}` : 'No upstream'}>
        {snapshot?.upstream && <><ArrowUp />{snapshot.ahead}<ArrowDown />{snapshot.behind}</>}
      </span>
      <button type="button" disabled={locked} onClick={() => void run({ kind: 'fetch' })}>Fetch</button>
      <button type="button" disabled={locked} onClick={() => {
        void confirm('Fast-forward this checkout from its upstream branch?', 'Pull').then((approved) => {
          if (approved) void run({ kind: 'pull', confirmed: true });
        });
      }}>Pull</button>
      <button type="button" disabled={locked} onClick={() => void run({ kind: 'push' })}>Push</button>
      <button type="button" className="icon-button" title="Refresh Git status" aria-label="Refresh Git status" onClick={refresh}><RefreshCw /></button>
    </div>
    <form className="checkout-toolbar checkout-form" onSubmit={(event) => {
      event.preventDefault();
      if (onMain) return;
      if (!message.trim() || locked || hasConflicts) return;
      void run({ kind: 'commit', message }).then((success) => { if (success) setMessage(''); });
    }}>
      <input aria-label="Commit message" placeholder="Commit message" value={message} disabled={busy || pendingMerge}
        onChange={(event) => setMessage(event.target.value)} />
      <button type="button" className="icon-button" title="Generate commit message" aria-label="Generate commit message"
        disabled={locked || hasConflicts || pendingMerge || (onMain || prBranch ? !hasChanges : !hasStaged)}
        onClick={() => void run({ kind: 'generateCommitMessage', all: !!(onMain || prBranch) })}><Sparkles /></button>
      <button type="button" disabled={locked || !snapshot?.changes.some((file) => file.unstaged || file.untracked) && !snapshot?.truncated}
        onClick={() => void run({ kind: 'stageAll' })}>Stage all</button>
      {!onMain && <button type="submit" disabled={locked || hasConflicts || !message.trim() || !snapshot?.changes.some((file) => file.staged)}>Commit</button>}
      {(onMain || prBranch) && <div className="checkout-merge-actions">
        <button type="button" disabled={prDisabled} onClick={submitPr}>
          {pendingMerge ? 'Retry PR & Merge' : 'PR & Merge into main'}
        </button>
        <button type="button" className="icon-button" title="AI messages for PR & Merge" aria-label="AI messages for PR & Merge"
          aria-pressed={aiMerge} disabled={locked} onClick={() => setAiMerge(!aiMerge)}><Sparkles /></button>
      </div>}
      <select aria-label="Git actions" value="" onChange={(event) => menu(event.target.value)}>
        <option value="" disabled>Actions</option>
        <option value="unstageAll" disabled={locked}>Unstage all</option>
        <option value="createBranch" disabled={locked}>Create branch</option>
        <option value="compare">Compare branches</option>
        <option value="stash" disabled={locked}>Stash changes</option>
        <option value="stashPop" disabled={locked}>Apply latest stash</option>
        <option value="history">Commit history</option>
      </select>
    </form>
    <Presence open={!!mode} variant="fold">
      {mode && <form className="checkout-toolbar checkout-form" onSubmit={(event) => {
        event.preventDefault();
        if (mode === 'createBranch' && newBranch.trim()) {
          void run({ kind: 'createBranch', branch: newBranch.trim() }).then((success) => {
            if (success) { setMode(undefined); setNewBranch(''); }
          });
        } else if (mode === 'compare' && branch) {
          void run({ kind: 'compare', branch }, { title: `Changes from the merge base to ${branch}`, diff: true });
        }
      }}>
        {mode === 'createBranch'
          ? <input aria-label="New branch name" autoCapitalize="none" autoCorrect="off" spellCheck={false}
              placeholder="New branch name" value={newBranch} onChange={(event) => setNewBranch(event.target.value)} />
          : <select className="checkout-branch-select" aria-label="Target branch" value={branch} onChange={(event) => setBranch(event.target.value)}>
              <option value="" disabled>Select branch</option>
              {branches.filter((name) => name !== snapshot?.branch).map((name) => <option key={name}>{name}</option>)}
            </select>}
        <button type="submit" disabled={mode === 'createBranch' ? locked || !newBranch.trim() : busy || !branch}>
          {mode === 'createBranch' ? 'Create' : 'Compare'}
        </button>
        <button type="button" className="icon-button" title="Cancel branch action" aria-label="Cancel branch action" onClick={() => setMode(undefined)}><X /></button>
      </form>}
    </Presence>
    {snapshot?.locked && <div className="checkout-note" role="status">Git is using an index lock. Wait for it to finish.</div>}
    {(failure || statusError) && <div className="checkout-note checkout-failure" role="alert">{failure || statusError}</div>}
    <div className="checkout-console-layout" data-console={!!output}>
      <div className={'checkout-split' + (detail ? ' checkout-has-detail' : '')}>
        <div className="checkout-list" aria-label="Changed files">
          {snapshot?.changes.length === 0 && !snapshot.truncated && <div className="checkout-note">Working tree clean</div>}
          {snapshot?.truncated && <div className="checkout-note">Some changed paths could not be shown</div>}
          {groups.map(({ name, filter, staged }) => {
            const files = snapshot?.changes.filter(filter);
            if (!files?.length) return null;
            return <section key={name} aria-label={name}>
              <h4 className="checkout-section">{name} <span>{files.length}</span></h4>
              {files.map((file) => <div key={file.path} className="checkout-change">
                <button type="button" className="checkout-file" title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
                  onClick={() => void run({ kind: 'diff', path: file.path, oldPath: file.oldPath, staged, untracked: file.untracked },
                    { title: (staged ? 'Staged · ' : '') + file.path, diff: true })}>
                  <FileIcon entry={{ name: file.path, path: file.path, directory: false, symlink: false }} />
                  <span className="checkout-file-name">{checkoutFileName(file.path)}</span>
                  {file.path.includes('/') && <span className="checkout-path">{file.path.slice(0, file.path.lastIndexOf('/'))}</span>}
                  <ChangeMark change={file} />
                </button>
                {!staged && !file.conflict && <button type="button" className="icon-button" disabled={locked}
                  title={file.untracked ? 'Discard file' : 'Restore file'}
                  aria-label={(file.untracked ? 'Discard ' : 'Restore ') + file.path}
                  onClick={() => void confirm(file.untracked ? `Permanently delete ${file.path}?` : `Discard unstaged changes to ${file.path}?`, file.untracked ? 'Delete file' : 'Restore file').then((approved) => {
                    if (approved) void run({ kind: 'discard', path: file.path, untracked: file.untracked, confirmed: true });
                  })}><X /></button>}
                <button type="button" className="icon-button" disabled={locked} title={staged ? 'Unstage' : file.conflict ? 'Stage resolution' : 'Stage'}
                  aria-label={(staged ? 'Unstage ' : 'Stage ') + file.path}
                  onClick={() => void run({ kind: staged ? 'unstage' : 'stage', path: file.path, oldPath: file.oldPath })}>{staged ? <Minus /> : <Plus />}</button>
              </div>)}
            </section>;
          })}
        </div>
        <Presence open={!!detail} variant="pane" className="checkout-detail-pane">
          {detail && <section className="checkout-detail" aria-label={detail.title}>
            <div className="checkout-detail-header">
              <span title={detail.title}>{detail.title}</span>
              <button type="button" className="icon-button" title="Close details" aria-label="Close details" onClick={() => setDetail(undefined)}><X /></button>
            </div>
            <div className="checkout-preview-content motion-reveal" key={detail.title}>
              <CodeView reply={detail.reply} diff={detail.diff} />
            </div>
          </section>}
        </Presence>
      </div>
      {output && <GitConsole key={output.startedAt} output={output} onDismiss={dismissOutput} />}
    </div>
  </div>;
}
