import { useSessionPanel } from '../../hooks/useSessionPanel';
import { lazy, Suspense, useLayoutEffect, useRef, useState } from 'react';
import { CircleHelp, Expand, FolderTree, GitBranch, GitFork, GripVertical, List, Maximize2, Minimize2, Pencil, Play, SquareTerminal, X } from 'lucide-react';
import { Branches } from '../checkout/Branches';
import { CodexQuestions } from './CodexQuestions';
import { Composer } from './Composer';
import { TerminalDictate } from './TerminalDictate';
import type { TerminalHandle } from './Terminal';
import { Explorer } from '../checkout/Explorer';
import { Output } from './Output';
import { SourceControl } from '../checkout/SourceControl';
import { Presence } from '../motion/Presence';
import type { LaunchMode, LaunchRequest, LiveState, Preferences, Repository, Session, Tab } from '../../shared/types/workspace';

const tabs = [
  { title: 'Terminal', Icon: SquareTerminal },
  { title: 'Explorer', Icon: FolderTree },
  { title: 'Source Control', Icon: GitBranch },
  { title: 'Branches', Icon: GitFork },
  { title: 'Output', Icon: List },
] as const;

const Terminal = lazy(() => import('./Terminal').then((module) => ({ default: module.Terminal })));

export function StatusDot({ state }: { state: LiveState['status'] }) {
  return <span className={'status-dot status-' + state} aria-hidden="true" />;
}

export function SessionPanel({ session, repo, request, live, preferences, terminalFocus, requestedView, visible, maximized, composer, selected, onFocus, onMaximize, onMoveEarlier, onMoveLater, onMoveTo, onClose, onLaunch, onLaunchSettled, onComposer, onSwitchBranch }: {
  session: Session;
  repo: Repository;
  request: LaunchRequest | undefined;
  live: LiveState | undefined;
  preferences: Preferences;
  terminalFocus?: number;
  requestedView?: { tab: Tab };
  visible: boolean;
  maximized: boolean;
  composer: boolean;
  selected: boolean;
  onFocus: () => void;
  onMaximize?: () => void;
  onMoveEarlier?: () => void;
  onMoveLater?: () => void;
  onMoveTo: (target: string) => void;
  onClose: () => void;
  onLaunch: (mode: LaunchMode, threadId?: string | null) => void;
  onLaunchSettled: (message?: string) => void;
  onComposer: () => void;
  onSwitchBranch: (branch: string, checkout: string | null, onProgress: (line: string) => void) => Promise<boolean>;
}) {
  const [moveMenu, setMoveMenu] = useState(false);
  const moveButton = useRef<HTMLButtonElement>(null);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const dragged = useRef(false);
  const terminal = useRef<TerminalHandle>(null);
  const composing = composer;
  const id = session.id;
  const tabButtons = useRef<Array<HTMLButtonElement | null>>([]);
  const tabIndicator = useRef<HTMLSpanElement>(null);
  const composerTransition = useRef<HTMLDivElement>(null);
  const { tab, setTab, branch, error, readyKey, status, displayStatus, thread, resumeThread, checkingResume, launchKey, connect, write, resize, report, start, isStopped, hasFailed, processLabel, editor, chooseComposer, send, clipboard } =
    useSessionPanel({ session, request, live, visible, plainFolder: repo.plainFolder, terminalFocus, requestedView, composing, codexPath: preferences.codexPath, onLaunch, onLaunchSettled, onComposer });

  const codex = request?.mode === 'codex';
  const [sourceControlOpened, setSourceControlOpened] = useState(false);
  if (tab === 'Source Control' && !sourceControlOpened) setSourceControlOpened(true);
  const question = codex && !isStopped && !hasFailed ? live?.questionRequests?.[0] : undefined;
  const copyOnly = !!request && readyKey === launchKey && !isStopped && !hasFailed
    && (request.mode === 'shell' || (codex && status === 'unknown' && !thread));
  const dictationAvailable = /Mac/.test(navigator.platform) && !!request && readyKey === launchKey
    && !isStopped && !hasFailed && (codex || request.mode === 'shell');

  const availableTabs = repo.plainFolder ? tabs.filter(({ title }) => title !== 'Source Control' && title !== 'Branches') : tabs;
  const [explorerOpened, setExplorerOpened] = useState(false);
  if (tab === 'Explorer' && !explorerOpened) setExplorerOpened(true);
  const outputIndex = availableTabs.length - 1;
  const index = availableTabs.findIndex(({ title }) => title === tab);
  const [slide, setSlide] = useState<{ index: number; direction?: 'forward' | 'backward' }>({ index });
  if (slide.index !== index) setSlide({ index, direction: index > slide.index ? 'forward' : 'backward' });

  useLayoutEffect(() => {
    const button = tabButtons.current[index];
    const indicator = tabIndicator.current;
    if (!button || !indicator) return;
    const measure = () => {
      if (!button.offsetWidth) return;
      indicator.style.setProperty('--tab-left', button.offsetLeft + 'px');
      indicator.style.setProperty('--tab-width', String(button.offsetWidth));
    };
    measure();
    const watcher = new ResizeObserver(() => {
      measure();
      if (button.offsetWidth) indicator.dataset.ready = 'true';
    });
    for (const candidate of tabButtons.current) if (candidate) watcher.observe(candidate);
    return () => watcher.disconnect();
  }, [index, repo.plainFolder]);

  return <article className="session-panel" data-selected={selected || undefined} aria-label={session.name} onPointerDown={onFocus} onFocusCapture={onFocus}>
    <header className="session-header" tabIndex={0} aria-label={session.name + ' terminal header' + (selected ? ', selected' : '')}
      onPointerDown={(event) => {
        if (event.button === 0 && event.target instanceof Element && !event.target.closest('button')) {
          event.preventDefault();
          event.currentTarget.focus({ preventScroll: true });
        }
      }}>
      <div className="session-title">
        <div className="session-reorder" onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) setMoveMenu(false);
        }} onKeyDown={(event) => {
          if (event.key === 'Escape' && moveMenu) {
            event.preventDefault();
            moveButton.current?.focus();
            setMoveMenu(false);
          }
        }}>
          <button type="button" ref={moveButton} className="drag-handle"
            aria-label="Reorder session" aria-expanded={moveMenu} title="Reorder session"
            disabled={!onMoveEarlier && !onMoveLater}
            onClick={(event) => {
              if (event.detail && dragged.current) {
                dragged.current = false;
                return;
              }
              setMoveMenu((open) => !open);
            }}
            onPointerDown={(event) => {
              if (event.button !== 0 || !event.isPrimary) return;
              dragged.current = false;
              drag.current = { x: event.clientX, y: event.clientY, moved: false };
              event.currentTarget.setPointerCapture(event.pointerId);
            }}
            onPointerMove={(event) => {
              const origin = drag.current;
              if (!origin || origin.moved || Math.hypot(event.clientX - origin.x, event.clientY - origin.y) < 6) return;
              origin.moved = true;
              setMoveMenu(false);
            }}
            onPointerUp={(event) => {
              const moved = drag.current?.moved;
              drag.current = null;
              if (!moved) return;
              dragged.current = true;
              const target = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('[data-panel]')?.dataset.panel;
              if (target && target !== id) onMoveTo(target);
            }}
            onLostPointerCapture={() => { drag.current = null; }}><GripVertical /></button>
          <Presence open={moveMenu} variant="popover" className="session-reorder-options" role="group" aria-label="Reorder session">
            <button type="button" disabled={!onMoveEarlier} onClick={() => {
              onMoveEarlier?.();
              moveButton.current?.focus();
              setMoveMenu(false);
            }}>Move earlier</button>
            <button type="button" disabled={!onMoveLater} onClick={() => {
              onMoveLater?.();
              moveButton.current?.focus();
              setMoveMenu(false);
            }}>Move later</button>
          </Presence>
        </div>
        <StatusDot state={question ? 'needsInput' : displayStatus} />
        <strong title={session.name}>{session.name}</strong>
        <span className="checkout-name" title={session.cwd}>{repo.name}</span>
      </div>
      <div className="session-actions">
        <span className={'state-label label-' + displayStatus} title={live?.message || processLabel}>{processLabel}</span>
        {onMaximize && <button className="icon-button" title={maximized ? 'Restore grid' : 'Maximize session'}
          aria-label={maximized ? 'Restore grid' : 'Maximize session'} onClick={onMaximize}>{maximized ? <Minimize2 /> : <Maximize2 />}</button>}
        <button className="icon-button" title="Close session" aria-label="Close session" onClick={onClose}><X /></button>
      </div>
    </header>
    <div className="session-strip">
      <div className="session-tabs" role="tablist" aria-label={session.name + ' views'}>
        {availableTabs.map(({ title, Icon }, index) => <button key={title} role="tab" aria-selected={tab === title} title={title} aria-label={title}
          id={id + '-tab-' + index} aria-controls={id + '-view-' + index} tabIndex={tab === title ? 0 : -1}
          ref={(button) => { tabButtons.current[index] = button; }}
          onKeyDown={(event) => {
            const next = { ArrowLeft: (index + availableTabs.length - 1) % availableTabs.length,
              ArrowRight: (index + 1) % availableTabs.length, Home: 0, End: availableTabs.length - 1 }[event.key];
            if (next === undefined) return;
            event.preventDefault();
            setTab(availableTabs[next]!.title);
            tabButtons.current[next]?.focus();
          }}
          onClick={() => setTab(title)}><Icon /> <span>{title}</span></button>)}
        <span ref={tabIndicator} className="session-tab-indicator" aria-hidden="true" />
      </div>
      {branch && <span className="branch" title={branch}><GitBranch /> <span>{branch}</span></span>}
    </div>
    <div className="session-body">
      {question && <CodexQuestions key={question.token} id={id} request={question}
        onAnswered={() => { if (tab === 'Terminal') terminal.current?.focus(); }} />}
      <div className="session-view" data-direction={slide.direction} id={id + '-view-0'} role="tabpanel" aria-labelledby={id + '-tab-0'} hidden={tab !== 'Terminal'}>
        {request && <div className="terminal-area">
          <Suspense fallback={null}>
            <Terminal ref={terminal} key={launchKey} codex={codex} connect={connect} write={write} resize={resize} clipboard={clipboard}
              visible={visible && tab === 'Terminal'} focusRequest={!composing ? terminalFocus : undefined} resizeTransition={composerTransition}
              optionIsMeta={preferences.optionIsMeta} multilineKey={request.mode === 'codex' ? preferences.multilineKey : 'native'} onError={report} />
          </Suspense>
        </div>}
        {(isStopped || hasFailed) && <div className={'launch-strip' + (!request ? ' launch-empty' : '')}>
          {hasFailed
            ? <span className="error-text" role="status">{error || live?.message || 'The process failed.'}</span>
            : isStopped && live?.message && <span role="status">{live.message}</span>}
          {(isStopped || !!error) && <>
            <button className="primary" disabled={checkingResume} onClick={() => start('codex', resumeThread)}><Play /> {checkingResume ? 'Checking history…' : resumeThread ? 'Resume Codex' : 'Start Codex'}</button>
            {resumeThread && <button onClick={() => start('codex', null)}>New conversation</button>}
            <button onClick={() => start('shell')}><SquareTerminal /> Shell</button>
            {repo.settings.setupProgram && <button onClick={() => start('setup')}>Run setup</button>}
          </>}
        </div>}
        {!isStopped && !hasFailed && (codex || dictationAvailable) && (
          codex && (status === 'needsApproval' || status === 'needsInput')
            ? (!question || status === 'needsApproval') && <div className="terminal-footer attention"><CircleHelp /> {status === 'needsApproval' ? 'Review in the terminal' : 'Answer in the terminal'}</div>
            : <div className="terminal-footer">
              {dictationAvailable && visible && tab === 'Terminal' && !composing && <TerminalDictate key={launchKey} terminal={terminal} />}
              {codex && <span className="terminal-footer-spacer" />}
              {codex && live?.canCompose && <button onClick={chooseComposer} title="Compose (⌘⇧Enter)"><Pencil /> Compose</button>}
              {codex && <button onClick={editor} title="Open the Codex prompt editor (Ctrl+G)" disabled={readyKey !== launchKey}><Expand /> Prompt editor</button>}
            </div>
        )}
        <Presence open={composing} variant="fold" className="composer-presence" elementRef={composerTransition}>
          <Composer key={launchKey} sessionName={session.name} threadId={thread} canCompose={!!live?.canCompose && !isStopped && !hasFailed}
            visible={composing && visible && tab === 'Terminal'}
            copyOnly={copyOnly} copy={clipboard.write} send={send} onClose={onComposer} />
        </Presence>
      </div>
      <div className="session-view" id={id + '-view-1'} role="tabpanel" aria-labelledby={id + '-tab-1'} hidden={tab !== 'Explorer'}>
        {explorerOpened && <Explorer key={session.cwd} cwd={session.cwd} plain={!!repo.plainFolder} visible={tab === 'Explorer' && visible} />}
      </div>
      {!repo.plainFolder && <>
        <div className="session-view" data-direction={slide.direction} id={id + '-view-2'} role="tabpanel" aria-labelledby={id + '-tab-2'} hidden={tab !== 'Source Control'}>
          {sourceControlOpened && <SourceControl key={session.cwd} cwd={session.cwd} />}
        </div>
        <div className="session-view" data-direction={slide.direction} id={id + '-view-3'} role="tabpanel" aria-labelledby={id + '-tab-3'} hidden={tab !== 'Branches'}>
          <Branches key={session.cwd} session={session} onSwitch={onSwitchBranch} visible={tab === 'Branches' && visible}
            agentBusy={request?.mode === 'codex' && !isStopped && ['working', 'needsApproval', 'needsInput'].includes(status)} />
        </div>
      </>}
      <div className="session-view" data-direction={slide.direction} id={id + '-view-' + outputIndex} role="tabpanel"
        aria-labelledby={id + '-tab-' + outputIndex} hidden={tab !== 'Output'}>
        <Output key={session.cwd} id={id} visible={visible && tab === 'Output'} />
      </div>
    </div>
  </article>;
}
