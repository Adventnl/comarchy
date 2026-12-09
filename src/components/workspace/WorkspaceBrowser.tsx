import { useRef, useState } from 'react';
import { ArrowLeft, ArrowRight, RotateCw, X } from 'lucide-react';
import { useWorkspaceBrowser } from '../../hooks/useWorkspaceBrowser';

export function WorkspaceBrowser({ id, open, onClose }: { id: string; open: boolean; onClose: () => void }) {
  const { host, state, act, commandError, setCommandError, viewportError } = useWorkspaceBrowser(id, open);
  const address = useRef<HTMLInputElement>(null);
  const [edit, setEdit] = useState<{ value: string; url?: string }>();
  const draft = edit?.url === state?.url ? edit?.value : undefined;
  const url = draft ?? state?.url ?? '';
  const pageError = viewportError || state?.error;

  return <section className="workspace-browser" id="workspace-browser" aria-label="Workspace browser" inert={!open}
    onKeyDown={(event) => {
      if (event.metaKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'w') {
        event.preventDefault();
        onClose();
      }
    }}>
    <form className="browser-toolbar" onSubmit={async (event) => {
      event.preventDefault();
      const submitted = address.current?.value.trim();
      if (!submitted) return;
      if (await act({ type: 'navigate', url: submitted })) setEdit((current) => current === edit ? undefined : current);
    }}>
      <button type="button" className="icon-button" title="Back" aria-label="Back"
        disabled={!state?.canGoBack} onClick={() => void act({ type: 'back' })}><ArrowLeft /></button>
      <button type="button" className="icon-button" title="Forward" aria-label="Forward"
        disabled={!state?.canGoForward} onClick={() => void act({ type: 'forward' })}><ArrowRight /></button>
      <button type="button" className="icon-button" title={state?.loading ? 'Stop loading' : 'Reload'}
        aria-label={state?.loading ? 'Stop loading' : 'Reload'} disabled={!state?.url && !state?.loading}
        onClick={() => void act({ type: state?.loading ? 'stop' : 'reload' })}>
        {state?.loading ? <X /> : <RotateCw />}
      </button>
      <input ref={address} type="text" aria-label="Web address" placeholder="localhost:3000 or URL"
        value={url} autoCorrect="off" spellCheck={false} aria-invalid={commandError ? true : undefined}
        onChange={(event) => { setEdit({ value: event.currentTarget.value, url: state?.url }); setCommandError(''); }}
        onKeyDown={(event) => {
          if (event.key === 'Escape' && draft !== undefined) {
            event.stopPropagation();
            setEdit(undefined);
            setCommandError('');
          }
        }} />
      <button type="button" className="icon-button" title="Close browser" aria-label="Close browser" onClick={onClose}><X /></button>
    </form>
    {commandError && <div className="browser-address-error" role="alert">{commandError}</div>}
    <div className="browser-page" ref={host} aria-busy={state?.loading || undefined}>
      {pageError ? <div className="browser-message" role="status">
        <span>{pageError}</span>
        {state?.url && !viewportError && <button type="button" onClick={() => void act({ type: 'reload' })}>Retry</button>}
      </div> : state?.loading && <div className="browser-message" role="status">Loading…</div>}
    </div>
  </section>;
}
