import { Dialog } from '../session/Dialogs';
import { useRepositoryCleanup } from '../../hooks/useRepositoryCleanup';

export function CleanupDialog({ workspaceId, ids, onClose }: {
  workspaceId: string;
  ids: string[];
  onClose: () => void;
}) {
  const { phase, results, error, progress, outcomes, plannedCount, finished, canApply, apply, rescan } = useRepositoryCleanup(workspaceId, ids);
  const failed = !!error || results.some((result) => result.error);
  const working = phase === 'scan' || phase === 'apply';
  const completed = progress?.completed ?? 0;
  const total = finished?.total ?? progress?.total ?? (phase === 'apply' ? plannedCount : ids.length);
  const indeterminate = working && total === 1 && completed === 0;
  const percent = finished ? 100 : Math.floor(100 * completed / Math.max(1, total));
  const action = phase === 'scan' ? 'Scanning' : progress?.deleting ? 'Deleting artifacts in' : 'Checking';
  let activity = phase === 'scan' ? 'Scanning repositories…' : 'Preparing cleanup…';
  if (progress?.name) activity = `${action} ${progress.name}…`;
  else if (completed === total) activity = 'Finishing…';
  else if (completed) activity = 'Preparing next repository…';
  const headline = finished ? `Cleaned ${finished.cleaned} of ${total} repositories${finished.failed ? ` · ${finished.failed} failed` : ''}` : activity;
  return <Dialog title="Clean build artifacts" wide onClose={onClose} busy={phase === 'apply'}>
    {(working || finished) && <div className="cleanup-progress">
      <div className="cleanup-progress-heading" role="status">
        <span>{headline}</span>
        {!indeterminate && <span>{percent}%</span>}
      </div>
      <progress aria-label={phase === 'scan' ? 'Scan progress' : 'Cleanup progress'} max={100} value={indeterminate ? undefined : percent} />
    </div>}
    {error && <p className="error-text" role="alert">{error}</p>}
    {!!results.length && <ul className="cleanup-results">
      {results.map((result) => {
        const repoError = result.error || outcomes.get(result.id);
        const active = progress?.id === result.id && !!progress.name;
        return <li key={result.id} title={result.path}>
          <strong>{result.name}</strong>
          {repoError ? <p className="error-text">{repoError}</p>
            : !result.output.trim() ? <p>No build artifacts found</p>
            : phase === 'review' || finished ? <pre>{result.output.trimEnd()}</pre>
            : <p className="muted">{outcomes.has(result.id) ? 'Cleaned' : phase === 'done' ? 'No result' : active ? 'In progress…' : 'Waiting'}</p>}
        </li>;
      })}
    </ul>}
    <div className="cleanup-dialog-actions">
      <button type="button" disabled={phase === 'apply'} onClick={onClose}>{phase === 'done' || (phase === 'review' && !canApply) ? 'Close' : 'Cancel'}</button>
      {failed && (phase === 'review' || phase === 'done') && <button type="button" onClick={rescan}>Scan again</button>}
      {canApply && <button type="button" className="primary" onClick={() => void apply()}>Clean artifacts</button>}
    </div>
  </Dialog>;
}
