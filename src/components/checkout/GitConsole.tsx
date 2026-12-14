import { useEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import type { GitOutput } from '../../hooks/useGitOutput';

export function GitConsole({ output, onDismiss }: { output: GitOutput; onDismiss: () => void }) {
  const { label, startedAt, lastOutputAt, lines, result } = output;
  const [now, setNow] = useState(startedAt);
  const log = useRef<HTMLPreElement>(null);
  const follow = useRef(true);

  useEffect(() => {
    if (result) return;
    const timer = window.setInterval(() => setNow(performance.now()), 1000);
    return () => window.clearInterval(timer);
  }, [result]);

  useEffect(() => {
    if (follow.current && log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [lines]);

  const elapsed = Math.max(0, Math.floor((now - startedAt) / 1000));
  const idle = Math.floor((now - lastOutputAt) / 1000);

  return <section className="checkout-console" aria-label="Git console">
    <div className="checkout-detail-header">
      <span role="status">{label} · {result ? (result.success ? 'Complete' : 'Failed') : 'Running'}</span>
      {result
        ? <button type="button" className="icon-button" onClick={onDismiss} aria-label="Close Git console"><X /></button>
        : <time className="checkout-console-time">{elapsed}s</time>}
    </div>
    <pre ref={log} tabIndex={0} aria-label="Git output log" onScroll={({ currentTarget }) => {
      follow.current = currentTarget.scrollHeight - currentTarget.scrollTop - currentTarget.clientHeight < 12;
    }}>{lines.join('\n')}</pre>
    {result?.message && <div className={'checkout-console-status' + (result.success ? '' : ' checkout-failure')}
      role={result.success ? 'status' : 'alert'}>{result.message}</div>}
    {!result && idle >= 5 && <div className="checkout-console-status">No new output for {idle}s</div>}
  </section>;
}
