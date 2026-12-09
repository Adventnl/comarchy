import { useEffect, useRef, type RefObject } from 'react';
import { Mic, Square } from 'lucide-react';
import { useTerminalDictation } from '../../hooks/useTerminalDictation';
import type { TerminalHandle } from './Terminal';

const labels = {
  idle: 'Dictate',
  starting: 'Starting microphone…',
  recording: 'Stop recording',
  transcribing: 'Transcribing…',
};

export function TerminalDictate({ terminal }: { terminal: RefObject<TerminalHandle | null> }) {
  const { toggle, phase, error } = useTerminalDictation();
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    function shortcut(event: KeyboardEvent) {
      if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || event.isComposing
        || event.key.toLowerCase() !== 'u' || !(event.target instanceof Element)) return;
      const surface = button.current?.closest('.session-view, .agent-panel');
      if (event.target !== button.current
        && (!surface?.contains(event.target) || !event.target.closest('.terminal-host'))) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) button.current?.click();
    }
    document.addEventListener('keydown', shortcut, true);
    return () => document.removeEventListener('keydown', shortcut, true);
  }, []);

  const recording = phase === 'recording';
  return <>
    <button type="button" ref={button} data-recording={recording || undefined} title={labels[phase] + ' (⌘U)'}
      aria-keyshortcuts="Meta+U" aria-busy={phase === 'starting' || phase === 'transcribing'}
      aria-disabled={phase === 'transcribing'} onClick={(event) => {
        const editor = terminal.current;
        if (!editor || phase === 'transcribing') return;
        if (phase === 'idle' && !event.currentTarget.closest('.session-view, .agent-panel')?.contains(document.activeElement)) {
          event.currentTarget.focus();
        }
        void toggle((text) => {
          editor.insertDraft(text);
          if (document.activeElement === button.current) editor.focus();
        });
      }}>{recording ? <Square /> : <Mic />} {labels[phase]}</button>
    {error && <span className="terminal-dictation-error error-text" role="alert">{error}</span>}
  </>;
}
