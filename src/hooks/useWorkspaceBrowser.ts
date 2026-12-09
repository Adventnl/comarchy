import { useEffect, useRef, useState } from 'react';
import { browserConnector, type BrowserAction, type BrowserBounds, type BrowserState } from '../connectors/browserConnector';

// A departing pane must hide its native view before the next pane presents.
let pendingViewport = Promise.resolve();

function visibleBounds(host: HTMLDivElement): BrowserBounds | null {
  const { left, right, top, bottom, width, height } = host.getBoundingClientRect();
  if (width < 1 || height < 1 || document.querySelector('dialog[open]')) return null;
  for (const popover of document.querySelectorAll('.motion-popover:not([hidden])')) {
    const rect = popover.getBoundingClientRect();
    if (rect.width && rect.height && left < rect.right && right > rect.left && top < rect.bottom && bottom > rect.top) return null;
  }
  return { x: left, y: top, width, height };
}

export function useWorkspaceBrowser(id: string, open: boolean) {
  const host = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<BrowserState>();
  const [commandError, setCommandError] = useState('');
  const [viewportError, setViewportError] = useState('');

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    let frame = 0;
    let lastBounds: BrowserBounds | null | undefined;
    let lastPoll = -Infinity;
    let busy = false;
    function sync(now: number) {
      frame = requestAnimationFrame(sync);
      if (!host.current || busy) return;
      const bounds = visibleBounds(host.current);
      const changed = bounds?.x !== lastBounds?.x || bounds?.y !== lastBounds?.y
        || bounds?.width !== lastBounds?.width || bounds?.height !== lastBounds?.height;
      if (!changed && now - lastPoll < 250) return;
      lastBounds = bounds;
      lastPoll = now;
      busy = true;
      pendingViewport = pendingViewport.then(async () => {
        if (cancelled) return;
        try {
          const next = await browserConnector.viewport(id, bounds);
          if (cancelled) return;
          setState((previous) => previous?.url === next.url && previous.loading === next.loading
            && previous.canGoBack === next.canGoBack && previous.canGoForward === next.canGoForward
            && previous.error === next.error ? previous : next);
          setViewportError('');
        } catch (error) {
          if (!cancelled) setViewportError(String(error));
        }
      }).finally(() => { busy = false; });
    }
    frame = requestAnimationFrame(sync);
    return () => {
      cancelled = true;
      cancelAnimationFrame(frame);
      pendingViewport = pendingViewport.then(async () => {
        await browserConnector.viewport(id, null).catch(() => undefined);
      });
    };
  }, [id, open]);

  async function act(action: BrowserAction) {
    setCommandError('');
    try {
      await browserConnector.act(id, action);
      return true;
    } catch (error) {
      setCommandError(String(error));
      return false;
    }
  }

  return { host, state, act, commandError, setCommandError, viewportError };
}


export function useBrowserRequests(enabled: boolean, onRequested: (ids: string[]) => void) {
  useEffect(() => {
    if (!enabled) return;
    let mounted = true;
    const take = () => {
      void browserConnector.takeRequests().then((ids) => {
        if (mounted && ids.length) onRequested(ids);
      }, () => {});
    };
    const listening = browserConnector.onRequest(take);
    void listening.then(take, () => {});
    return () => {
      mounted = false;
      void listening.then((unlisten) => unlisten(), () => {});
    };
  }, [enabled, onRequested]);
}
