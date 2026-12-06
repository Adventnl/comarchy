import { Moon } from 'lucide-react';
import { useLayoutEffect, useRef, useState } from 'react';
import type { ShutdownStatus } from '../../shared/types/workspace';

function ClockDigit({ digit }: { digit: string }) {
  const [value, setValue] = useState({ digit, previous: digit });
  if (value.digit !== digit) setValue({ digit, previous: value.digit });
  return <span className="shutdown-digit">
    {value.previous !== digit && <span key={value.previous + '-out'} className="shutdown-digit-out">{value.previous}</span>}
    <span key={digit} className={value.previous === digit ? undefined : 'shutdown-digit-in'}>{digit}</span>
  </span>;
}

export function ShutdownControl({ status, pending, onToggle }: {
  status: ShutdownStatus;
  pending: boolean;
  onToggle: () => void;
}) {
  const armed = status.phase !== 'off' && status.phase !== 'failed';
  const phase = !armed && pending ? 'arming' : status.phase;
  const clock = status.phase === 'countdown'
    ? `${Math.floor(status.seconds / 60)}:${String(status.seconds % 60).padStart(2, '0')}`
    : undefined;
  const detail = clock ?? (phase === 'arming' ? 'Arming…'
    : phase === 'preparing' ? 'Permission…'
    : status.phase === 'waiting' ? status.active ? `${status.active} running` : 'Checking terminals…'
    : phase === 'blocked' ? 'Status unknown'
    : phase === 'requested' ? 'Shutting down…'
    : '');
  const disabled = pending || phase === 'requested';
  const lastReadout = useRef<{ phase: string; detail: string; clock?: string }>(undefined);
  useLayoutEffect(() => { if (detail) lastReadout.current = { phase, detail, clock }; }, [phase, detail, clock]);
  const rendered = detail ? { phase, detail, clock } : lastReadout.current;

  return <div className="shutdown-control" data-phase={phase} data-clock={!!rendered?.clock}>
    <button type="button" className="text-button shutdown-toggle" role="switch"
      aria-label="Shut down when idle" aria-checked={armed} aria-disabled={disabled || undefined}
      aria-describedby={clock ? 'shutdown-timer' : detail ? 'shutdown-status-label' : undefined}
      title={phase === 'blocked' ? 'Close terminals with unknown status to continue' : 'Shut down when idle'}
      onClick={() => { if (!disabled) onToggle(); }}>
      <Moon className="shutdown-moon" aria-hidden="true" />
      <span className="shutdown-readout" aria-hidden="true">
        <span className="shutdown-label" data-shown={!detail}>Shut down when idle</span>
        <span className="shutdown-detail" data-shown={!!detail}>
          {rendered && <span key={rendered.phase} className="shutdown-phase">
            {rendered.clock ? [...rendered.clock.padStart(5)].map((digit, index) => digit === ':' || digit === ' '
              ? <span className="shutdown-digit" key={index}>{digit}</span>
              : <ClockDigit key={index} digit={digit} />) : rendered.detail}
          </span>}
        </span>
      </span>
      <span className="switch-track" aria-hidden="true" />
    </button>
    <span className="visually-hidden" id="shutdown-status-label" role="status">{clock ? '' : detail}</span>
    {clock && <span className="visually-hidden" id="shutdown-timer" role="timer">{clock}</span>}
  </div>;
}
