import { useEffect, useRef } from 'react';
import { ChevronRight, FolderClosed, FolderGit2, Square, SquareCheck } from 'lucide-react';
import type { Repository } from '../../shared/types/workspace';

export function RepositoryRow({ repo, selecting, selected, onExpand, onSelect }: {
  repo: Repository;
  selecting: boolean;
  selected: boolean;
  onExpand: () => void;
  onSelect: (range: boolean, toggle: boolean) => void;
}) {
  const press = useRef<{ timer: number; x: number; y: number; selected: boolean } | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(press.current?.timer), []);
  const cancelPress = () => window.clearTimeout(press.current?.timer);

  const disclosureLabel = `${repo.expanded ? 'Collapse' : 'Expand'} ${repo.name}`;
  const Icon = selecting ? (selected ? SquareCheck : Square) : (repo.plainFolder ? FolderClosed : FolderGit2);
  return <>
    <button className="icon-button row-action repo-disclosure" aria-expanded={repo.expanded}
      aria-label={disclosureLabel} title={disclosureLabel} onClick={onExpand}>
      <ChevronRight className="disclosure-chevron" />
    </button>
    <button className="tree-row repo-toggle" aria-expanded={selecting ? undefined : repo.expanded}
      aria-pressed={selecting ? selected : undefined} title={repo.path}
      onPointerDown={(event) => {
        cancelPress();
        press.current = undefined;
        if (selecting || !event.isPrimary || event.button !== 0 || event.shiftKey || event.metaKey || event.ctrlKey) return;
        const pending = { timer: 0, x: event.clientX, y: event.clientY, selected: false };
        pending.timer = window.setTimeout(() => {
          pending.selected = true;
          onSelect(false, true);
        }, 500);
        press.current = pending;
      }}
      onPointerMove={(event) => {
        const pending = press.current;
        if (pending && Math.hypot(event.clientX - pending.x, event.clientY - pending.y) > 8) cancelPress();
      }}
      onPointerUp={cancelPress} onPointerCancel={cancelPress} onPointerLeave={cancelPress}
      onContextMenu={(event) => { if (press.current) event.preventDefault(); }}
      onClick={(event) => {
        if (event.detail && press.current?.selected) {
          press.current = undefined;
          return;
        }
        const toggle = event.metaKey || event.ctrlKey;
        if (selecting || event.shiftKey || toggle) onSelect(event.shiftKey, selecting || toggle);
        else onExpand();
      }}>
      <Icon /><span>{repo.name}</span>
    </button>
  </>;
}
