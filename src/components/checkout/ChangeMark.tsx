import type { Change } from '../../shared/types/checkout';

const codeDescriptions: Record<string, string> = {
  A: 'added', C: 'copied', D: 'deleted', M: 'modified', R: 'renamed', T: 'type changed', U: 'conflicted', '?': 'untracked',
};

export function ChangeMark({ change }: { change?: Change }) {
  if (!change) return null;
  if (change.conflict) return <span className="checkout-mark marked-conflict" title="Merge conflict">U</span>;
  if (change.untracked) return <span className="checkout-mark marked-untracked" title="Untracked">?</span>;
  return <span className="checkout-marks">
    {change.staged && <span className="checkout-mark marked-staged" title={`Staged · ${codeDescriptions[change.staged] ?? change.staged}`}>{change.staged}</span>}
    {change.unstaged && <span className="checkout-mark marked-unstaged" title={`Unstaged · ${codeDescriptions[change.unstaged] ?? change.unstaged}`}>{change.unstaged}</span>}
  </span>;
}

