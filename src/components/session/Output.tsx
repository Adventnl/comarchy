import { useLayoutEffect, useRef, useState } from 'react';
import { Play, Square } from 'lucide-react';
import { useProgramOutput } from '../../hooks/useProgramOutput';

const terminalControls = /\x1b(?:\][^\x07]*?(?:\x07|\x1b\\)|\[[0-?]*[ -/]*[@-~]|[@-_])/g;

export function Output({ id, visible }: { id: string; visible: boolean }) {
  const { snapshot, error, pending, change } = useProgramOutput(id, visible);
  const [command, setCommand] = useState('');
  const log = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const running = snapshot?.running ?? false;

  useLayoutEffect(() => {
    const pane = log.current;
    if (visible && pane && following.current) pane.scrollTop = pane.scrollHeight;
  }, [snapshot, visible]);

  return <div className="program-output">
    {snapshot && <div className="program-summary">
      <code title={snapshot.command}>{snapshot.command}</code>
      <span role="status" className={snapshot.failed ? 'error-text' : undefined}>
        {pending === 'stop' ? 'Stopping…' : running ? 'Running' : snapshot.result}
      </span>
    </div>}
    <div ref={log} className="program-log" tabIndex={0} role="region" aria-label="Program logs"
      onScroll={(event) => {
        const pane = event.currentTarget;
        if (pane.clientHeight) following.current = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 16;
      }}>
      {snapshot?.truncated && <p className="muted">Showing recent output</p>}
      {snapshot?.log.length
        ? <pre>{snapshot.log.map(({ stderr, text }, index) => (
          <span key={index} className={stderr ? 'program-stderr' : undefined} title={stderr ? 'stderr' : undefined}>
            {text.replace(terminalControls, '').replace(/\r\n?/g, '\n')}
          </span>
        ))}</pre>
        : <p className="muted">{snapshot ? (running ? 'Waiting for output…' : 'No output') : 'Run a command to see its logs.'}</p>}
    </div>
    {error && <p className="program-error error-text" role="alert">{error}</p>}
    <form className="program-command" onSubmit={(event) => {
      event.preventDefault();
      if (command.trim() && !running && !pending) {
        following.current = true;
        void change('start', command);
      }
    }}>
      <input aria-label="Program command" placeholder="Enter a command" value={command}
        onChange={(event) => setCommand(event.target.value)} disabled={running || !!pending}
        autoCapitalize="off" autoCorrect="off" spellCheck={false} maxLength={4096} />
      {running
        ? <button type="button" disabled={!!pending} onClick={(event) => {
          event.preventDefault();
          void change('stop');
        }}><Square /> Stop</button>
        : <button className="primary" type="submit" disabled={!command.trim() || !!pending}><Play /> {pending === 'start' ? 'Starting…' : 'Run'}</button>}
    </form>
  </div>;
}
