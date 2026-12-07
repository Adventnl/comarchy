import { useEffect, useState } from 'react';
import type { RefObject } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';

export function useExplorerDrop(
  list: RefObject<HTMLDivElement | null>,
  visible: boolean,
  receive: (directory: string, paths: string[]) => void,
  report: (message: string) => void,
) {
  const [target, setTarget] = useState<string | null>(null);
  useEffect(() => {
    setTarget(null);
    if (!visible) return;
    let active = true;
    let draggingFiles = false;
    const listener = checkoutConnector.onFileDrop((event) => {
      if (!active) return;
      if (event.type === 'enter') draggingFiles = event.paths.length > 0;
      if (event.type === 'leave') {
        draggingFiles = false;
        setTarget(null);
        return;
      }
      if (!draggingFiles && event.type !== 'drop') return;
      if (event.type === 'drop') draggingFiles = false;
      const { x, y } = event.position;
      // WKWebView forwards AppKit points. WebView2 sends physical pixels.
      const scale = /Mac/.test(navigator.platform) ? 1 : window.devicePixelRatio;
      const element = document.elementFromPoint(x / scale, y / scale);
      const directory = list.current?.contains(element)
        ? (element?.closest<HTMLElement>('[data-drop-directory]')?.dataset.dropDirectory ?? '')
        : null;
      setTarget(event.type === 'drop' ? null : directory);
      if (event.type === 'drop' && directory !== null && event.paths.length) receive(directory, event.paths);
    });
    void listener.catch((reason) => {
      if (active) report('File drop is unavailable. ' + String(reason));
    });
    return () => {
      active = false;
      void listener.then((unlisten) => unlisten(), () => undefined);
    };
  }, [list, visible, receive, report]);
  return target;
}
