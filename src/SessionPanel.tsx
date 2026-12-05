import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react';
import type { Channel } from '@tauri-apps/api/core';
import { invoke } from '@tauri-apps/api/core';
import { CircleHelp, Expand, FolderTree, GitBranch, GitFork, GripVertical, Maximize2, Minimize2, Pencil, Play, SquareTerminal, X } from 'lucide-react';
import { Branches } from './Branches';
import { Composer } from './Composer';
import { Explorer, SourceControl, watchCheckout } from './checkout';
import type { LaunchMode, LaunchRequest, LiveState, Preferences, Repository, Session, Tab } from './model';
import { statusLabel } from './model';

const tabs = [
  { title: 'Terminal', Icon: SquareTerminal },
  { title: 'Explorer', Icon: FolderTree },
  { title: 'Source Control', Icon: GitBranch },
  { title: 'Branches', Icon: GitFork },
] as const;

const Terminal = lazy(() => import('./Terminal').then((module) => ({ default: module.Terminal })));

export function StatusDot({ state }: { state: LiveState['status'] }) {
  return <span className={'status-dot status-' + state} aria-hidden="true" />;
}

export function SessionPanel({ session, repo, request, live, preferences, active, terminalFocus, visible, maximized, composer, onFocus, onMaximize, onClose, onLaunch, onLaunchError, onComposer, onSwitchBranch }: {
  session: Session;
  repo: Repository;
  request: LaunchRequest | undefined;
  live: LiveState | undefined;
  preferences: Preferences;
  active: boolean;
  terminalFocus?: number;
  visible: boolean;
  maximized: boolean;
  composer: boolean;
  onFocus: () => void;
  onMaximize: () => void;
  onClose: () => void;
  onLaunch: (mode: LaunchMode, threadId?: string | null) => void;
  onLaunchError: (message: string) => void;
  onComposer: () => void;
  onSwitchBranch: (branch: string, checkout: string | null) => Promise<void>;
}) {
  const [tab, setTab] = useState<Tab>('Terminal');
  const [branch, setBranch] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [readyKey, setReady] = useState<string>();
  const tabButtons = useRef<Array<HTMLButtonElement | null>>([]);
  const status = live?.status ?? 'idle';
  const thread = live?.threadId ?? session.threadId;
  const composing = composer;
  const id = session.id;
  const launchKey = request?.key;
  const launchMode = request?.mode;
  const launchThread = request?.threadId;
  const shouldFork = request?.fork;

  useEffect(() => { if (composing) setTab('Terminal'); }, [composing]);
  useEffect(() => { if (terminalFocus !== undefined) setTab('Terminal'); }, [terminalFocus]);

  useEffect(() => {
    if (!visible) return;
    let disposed = false;
    const refresh = () => {
      void invoke<string | null>('checkout_branch', { cwd: session.cwd })
        .then((value) => { if (!disposed) setBranch(value); })
        .catch(() => { if (!disposed) setBranch(null); });
    };
    refresh();
    const stop = watchCheckout(session.cwd, refresh);
    return () => { disposed = true; stop(); };
  }, [session.cwd, visible]);

  const connect = useCallback((rows: number, cols: number, onData: Channel<ArrayBuffer>) => {
    setError('');
    return invoke<void>('start_terminal', { id, token: launchKey, mode: launchMode, threadId: launchThread ?? null, fork: shouldFork ?? false, rows, cols, onData })
      .then(() => { setReady(launchKey); }, (reason) => { onLaunchError(String(reason)); throw reason; });
  }, [id, launchKey, launchMode, launchThread, shouldFork, onLaunchError]);

  const write = useCallback((data: string) => invoke<void>('write_terminal', { token: launchKey, data }), [launchKey]);
  const resize = useCallback((rows: number, cols: number) => invoke<void>('resize_terminal', { token: launchKey, rows, cols }), [launchKey]);
  const report = useCallback((reason: unknown) => setError(String(reason)), []);
  const start = (mode: LaunchMode, threadId?: string | null) => {
    setError('');
    setTab('Terminal');
    onLaunch(mode, threadId);
  };

  const isStopped = !request || live?.running === false || status === 'disconnected';
  const hasFailed = !!error || (status === 'error' && !live?.canCompose);
  const processLabel = !isStopped && status === 'idle' && request?.mode !== 'codex'
    ? request?.mode === 'setup' ? 'Setup' : 'Shell'
    : statusLabel[status];
  const editor = () => {
    if (tab !== 'Terminal') setTab('Terminal');
    if (readyKey === launchKey && request?.mode === 'codex') void write('\x07').catch(report);
  };
  const chooseComposer = () => { setTab('Terminal'); onComposer(); };

  return <article className={'session-panel' + (active ? ' active' : '')} aria-label={session.name} onPointerDown={onFocus} onFocusCapture={onFocus}>
    <header className="session-header">
      <div className="session-title">
        <span title="Drag to reorder" className="drag-handle" draggable
          onDragStart={(event) => {
            event.dataTransfer.effectAllowed = 'move';
            event.dataTransfer.setData('application/x-comarchy-session', id);
          }}><GripVertical /></span>
        <StatusDot state={status} />
        <strong title={session.name}>{session.name}</strong>
        <span className="checkout-name" title={session.cwd}>{repo.name}</span>
      </div>
      <div className="session-actions">
        <span className={'state-label label-' + status} title={live?.message || processLabel}>{processLabel}</span>
        <button className="icon-button" title={maximized ? 'Restore grid' : 'Maximize session'}
          aria-label={maximized ? 'Restore grid' : 'Maximize session'} onClick={onMaximize}>{maximized ? <Minimize2 /> : <Maximize2 />}</button>
        <button className="icon-button" title="Close session" aria-label="Close session" onClick={onClose}><X /></button>
      </div>
    </header>
    <div className="session-strip">
      <div className="session-tabs" role="tablist" aria-label={session.name + ' views'}>
        {tabs.map(({ title, Icon }, index) => <button key={title} role="tab" aria-selected={tab === title} title={title} aria-label={title}
          id={id + '-tab-' + index} aria-controls={id + '-view-' + index} tabIndex={tab === title ? 0 : -1}
          ref={(button) => { tabButtons.current[index] = button; }}
          onKeyDown={(event) => {
            const next = { ArrowLeft: (index + tabs.length - 1) % tabs.length,
              ArrowRight: (index + 1) % tabs.length, Home: 0, End: tabs.length - 1 }[event.key];
            if (next === undefined) return;
            event.preventDefault();
            setTab(tabs[next]!.title);
            tabButtons.current[next]?.focus();
          }}
          onClick={() => setTab(title)}><Icon /> <span>{title}</span></button>)}
      </div>
      {branch && <span className="branch" title={branch}><GitBranch /> <span>{branch}</span></span>}
    </div>
    <div className="session-body">
      <div className="session-view" id={id + '-view-0'} role="tabpanel" aria-labelledby={id + '-tab-0'} hidden={tab !== 'Terminal'}>
        {request && <div className="terminal-area">
          <Suspense fallback={null}>
            <Terminal key={launchKey} connect={connect} write={write} resize={resize}
              visible={visible && tab === 'Terminal'} focusRequest={!composing ? terminalFocus : undefined}
              optionIsMeta={preferences.optionIsMeta} multilineKey={request.mode === 'codex' ? preferences.multilineKey : 'native'} onError={report} />
          </Suspense>
        </div>}
        {(isStopped || hasFailed) && <div className={'launch-strip' + (!request ? ' launch-empty' : '')}>
          {hasFailed && <span className="error-text">{error || live?.message || 'Codex encountered an error.'}</span>}
          {(isStopped || !!error) && <>
            <button className="primary" onClick={() => start('codex', thread)}><Play /> {thread ? 'Resume Codex' : 'Start Codex'}</button>
            {thread && <button onClick={() => start('codex', null)}>New conversation</button>}
            <button onClick={() => start('shell')}><SquareTerminal /> Shell</button>
            {repo.settings.setupProgram && <button onClick={() => start('setup')}>Run setup</button>}
          </>}
        </div>}
        {request?.mode === 'codex' && !isStopped && !hasFailed && (
          live?.status === 'needsApproval' || live?.status === 'needsInput'
            ? <div className="terminal-footer attention"><CircleHelp /> {live.status === 'needsApproval' ? 'Review in the terminal' : 'Answer in the terminal'}</div>
            : <div className="terminal-footer">
              {live?.canCompose && <button onClick={chooseComposer} title="Compose (⌘⇧Enter)"><Pencil /> Compose</button>}
              <button onClick={editor} title="Open the Codex prompt editor (Ctrl+G)" disabled={readyKey !== launchKey}><Expand /> Prompt editor</button>
            </div>
        )}
        {composing && <Composer sessionName={session.name} threadId={thread} canCompose={!!live?.canCompose} visible={visible && tab === 'Terminal'}
          send={(text, threadId) => invoke<void>('codex_send', { id, text, expectedThreadId: threadId })} onClose={onComposer} />}
      </div>
      <div className="session-view" id={id + '-view-1'} role="tabpanel" aria-labelledby={id + '-tab-1'} hidden={tab !== 'Explorer'}>
        {tab === 'Explorer' && <Explorer cwd={session.cwd} />}
      </div>
      <div className="session-view" id={id + '-view-2'} role="tabpanel" aria-labelledby={id + '-tab-2'} hidden={tab !== 'Source Control'}>
        {tab === 'Source Control' && <SourceControl key={session.cwd} cwd={session.cwd} />}
      </div>
      <div className="session-view" id={id + '-view-3'} role="tabpanel" aria-labelledby={id + '-tab-3'} hidden={tab !== 'Branches'}>
        <Branches key={session.cwd} session={session} onSwitch={onSwitchBranch} visible={tab === 'Branches' && visible}
          agentBusy={request?.mode === 'codex' && !isStopped && ['working', 'needsApproval', 'needsInput'].includes(status)} />
      </div>
    </div>
  </article>;
}
