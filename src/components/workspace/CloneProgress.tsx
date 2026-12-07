import { useEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import type { CloneOutput } from '../../shared/types/workspace';

export function CloneProgress({ output, onDismiss }: { output: CloneOutput; onDismiss: () => void }) {
  const { url, startedAt, lastOutputAt, lines, result } = output;
  const [now, setNow] = useState(startedAt);
  const log = useRef<HTMLPreElement>(null);
  const followOutput = useRef(true);

  useEffect(() => {
    if (result) return;
    const timer = window.setInterval(() => setNow(performance.now()), 1000);
    return () => window.clearInterval(timer);
  }, [result]);

  function scrollToLatest() {
    if (followOutput.current && log.current) log.current.scrollTop = log.current.scrollHeight;
  }

  useEffect(scrollToLatest, [lines]);

  const elapsed = Math.floor((now - startedAt) / 1000);
  const idle = Math.floor((now - lastOutputAt) / 1000);

  return <section className="clone-progress" aria-label="Clone progress">
    <div className="clone-progress-header">
      <div role="status">{result?.type === 'success' ? 'Cloned' : result?.type === 'error' ? 'Clone failed' : 'Cloning'} {url}</div>
      {result
        ? <button type="button" className="icon-button" aria-label="Dismiss clone output" onClick={onDismiss}><X /></button>
        : <span className="clone-progress-time">{elapsed}s</span>}
    </div>
    {result?.type === 'error'
      ? <div className="clone-progress-error" role="alert">{result.message}</div>
      : <div className="clone-progress-detail" data-preview={!result}>{result?.path ?? lines.at(-1) ?? 'Starting Git…'}</div>}
    {!result && idle >= 5 && <div className="clone-progress-idle">No new Git output for {idle}s</div>}
    {lines.length > 0 && <details onToggle={scrollToLatest}>
      <summary>Git output</summary>
      <pre ref={log} tabIndex={0} aria-label="Git output log" onScroll={(event) => {
        const { scrollHeight, scrollTop, clientHeight } = event.currentTarget;
        followOutput.current = scrollHeight - scrollTop - clientHeight < 12;
      }}>{lines.join('\n')}</pre>
    </details>}
  </section>;
}
