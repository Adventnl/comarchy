import { useLayoutEffect, useRef } from 'react';
import type { LiveState, Session } from '../../shared/types/workspace';
import { statusLabel } from '../../shared/utils/workspace';
import { StatusDot } from '../session/SessionPanel';

export function SessionTabs({ sessions, states, active, onSelect }: {
  sessions: Session[];
  states: Record<string, LiveState>;
  active: string;
  onSelect: (id: string) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [active]);

  return <div ref={list} className="workspace-tabs" role="tablist" aria-label="Terminal sessions">
    {sessions.map(({ id, name, cwd }, index) => {
      const live = states[id];
      const status = live?.questionRequests?.length ? 'needsInput' : live?.status ?? 'idle';
      return <button type="button" role="tab" key={id} id={'workspace-tab-' + id}
        aria-selected={active === id} aria-controls={'workspace-session-' + id}
        title={cwd + ' · ' + statusLabel[status]} tabIndex={active === id ? 0 : -1}
        onClick={() => onSelect(id)}
        onKeyDown={(event) => {
          const next = {
            ArrowLeft: (index + sessions.length - 1) % sessions.length,
            ArrowRight: (index + 1) % sessions.length,
            Home: 0,
            End: sessions.length - 1,
          }[event.key];
          if (next === undefined) return;
          event.preventDefault();
          onSelect(sessions[next]!.id);
          list.current?.querySelectorAll('button')[next]?.focus();
        }}>
        <StatusDot state={status} /><span>{name}</span>
      </button>;
    })}
  </div>;
}
