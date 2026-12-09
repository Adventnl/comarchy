import { lazy, Suspense, useRef } from 'react';
import { LoaderCircle, Play, Square, X } from 'lucide-react';
import { useAgentPanel } from '../../hooks/useAgentPanel';
import { CodexQuestions } from '../session/CodexQuestions';
import { COMARCHY_AGENT_ID } from '../../shared/types/workspace';
import { TerminalDictate } from '../session/TerminalDictate';
import type { TerminalHandle } from '../session/Terminal';
import type { LaunchRequest, LiveState, Preferences } from '../../shared/types/workspace';

const Terminal = lazy(() => import('../session/Terminal').then((module) => ({ default: module.Terminal })));

interface AgentPanelProps {
  open: boolean;
  focusRequest: number;
  preferences: Preferences;
  request?: LaunchRequest;
  live?: LiveState;
  onHide: () => void;
  onStart: () => void;
  onLaunchSettled: (message?: string) => void;
}

export function AgentPanel({ open, focusRequest, preferences, request, live, onHide, onStart, onLaunchSettled }: AgentPanelProps) {
  const terminal = useRef<TerminalHandle>(null);
  const panel = useAgentPanel(open, request, live, onStart, onLaunchSettled);
  const error = panel.error || (live?.status === 'error' || live?.status === 'disconnected' ? live.message : null);

  const question = panel.active && !error ? live?.questionRequests?.[0] : undefined;
  const dictationAvailable = /Mac/.test(navigator.platform) && panel.active && !panel.starting && !error;

  return <aside id="comarchy-agent-panel" className="agent-panel" aria-labelledby="agent-panel-title" inert={!open}>
    <header className="agent-panel-header">
      <h2 id="agent-panel-title">Comarchy Agent</h2>
      {panel.active
        ? <button type="button" className="icon-button" title="Stop agent" aria-label="Stop agent"
            disabled={panel.busy || panel.starting} onClick={() => { void panel.stop(); }}><Square /></button>
        : <button type="button" className="icon-button" title="Start agent" aria-label="Start agent"
            disabled={panel.busy} onClick={onStart}><Play /></button>}
      <button type="button" className="icon-button" title="Hide panel" aria-label="Hide panel" onClick={onHide}><X /></button>
    </header>
    {error && <p role="alert" className="agent-error">{error}</p>}
    {open && (!request || panel.starting) && !error && <p className="agent-message agent-starting" role="status">
      <LoaderCircle aria-hidden="true" /> Starting agent…
    </p>}
    {request && <div className="agent-terminal">
      <Suspense fallback={null}>
        <Terminal ref={terminal} key={request.key} codex visible={open} focusRequest={focusRequest}
          clipboard={panel.clipboard} connect={panel.connect} write={panel.write} resize={panel.resize}
          onError={panel.report} optionIsMeta={preferences.optionIsMeta} multilineKey={preferences.multilineKey} />
      </Suspense>
      {question && <CodexQuestions key={question.token} id={COMARCHY_AGENT_ID} request={question}
        onAnswered={() => terminal.current?.focus()} />}
    </div>}
    {open && dictationAvailable && !question && <div className="terminal-footer">
      <TerminalDictate key={request?.key} terminal={terminal} />
    </div>}
    {request && !panel.active && !error && <p className="agent-message" role="status">Agent stopped</p>}
  </aside>;
}
