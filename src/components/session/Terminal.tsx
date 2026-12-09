import { useEffect, useImperativeHandle, useLayoutEffect, useRef } from 'react';
import type { RefObject } from 'react';
import { FitAddon } from '@xterm/addon-fit';
import { Terminal as Xterm } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';

import type { Preferences } from '../../shared/types/workspace';
import { terminalTheme } from '../../shared/styles/terminalTheme';

export interface TerminalHandle {
  insertDraft(text: string): void;
  focus(): void;
}

interface TerminalProps {
  ref?: RefObject<TerminalHandle | null>;
  codex?: boolean;
  clipboard: { hasImage?: () => Promise<boolean>; read: () => Promise<string>; write: (text: string) => Promise<void> };
  connect(rows: number, cols: number, onData: (data: ArrayBuffer) => void): Promise<void>;
  write(data: string): Promise<void>;
  resize(rows: number, cols: number): Promise<void>;
  onError?(error: string): void;
  visible: boolean;
  focusRequest?: number;
  resizeTransition?: RefObject<HTMLDivElement | null>;
  optionIsMeta?: boolean;
  multilineKey?: Preferences['multilineKey'];
}

const isMac = /Mac/.test(navigator.platform);
export function Terminal(props: TerminalProps) {
  const host = useRef<HTMLDivElement>(null);
  const terminal = useRef<Xterm | null>(null);
  const lastFocus = useRef<number | undefined>(undefined);
  const current = useRef(props);
  const draftWriter = useRef<TerminalHandle['insertDraft']>(null);

  useImperativeHandle(props.ref, () => ({
    insertDraft(text) {
      draftWriter.current?.(text);
    },
    focus() {
      if (current.current.visible && document.hasFocus()) terminal.current?.focus();
    },
  }), []);

  useLayoutEffect(() => {
    current.current = props;
    if (terminal.current) {
      terminal.current.options.macOptionIsMeta = props.optionIsMeta ?? false;
    }
  });

  useEffect(() => {
    const element = host.current;
    if (!element) return;

    const xterm = new Xterm({
      allowTransparency: false,
      cursorBlink: false,
      cursorStyle: 'block',
      fontFamily: getComputedStyle(element).getPropertyValue('--mono').trim(),
      fontSize: 12,
      lineHeight: 1.22,
      macOptionIsMeta: current.current.optionIsMeta ?? false,
      scrollback: 6000,
      theme: terminalTheme,
    });
    const fit = new FitAddon();
    xterm.loadAddon(fit);
    xterm.open(element);
    terminal.current = xterm;

    let disposed = false;
    let connected = false;
    let frame = 0;
    let lastRows = 0;
    let lastCols = 0;
    let writes = Promise.resolve();
    let resizes = Promise.resolve();
    let pasteData: string | undefined;
    let resizeBarrier: Animation | undefined;

    const report = (error: unknown) => {
      if (!disposed) current.current.onError?.(
        error instanceof Error ? error.message : String(error),
      );
    };

    const fitVisible = () => {
      if (!current.current.visible || !element.clientWidth || !element.clientHeight) return;
      const transition = current.current.resizeTransition?.current?.getAnimations().find((animation) => animation.playState === 'running');
      if (transition) {
        if (transition !== resizeBarrier) {
          resizeBarrier = transition;
          const settleResize = () => {
            if (resizeBarrier !== transition) return;
            resizeBarrier = undefined;
            if (!disposed) queueFit();
          };
          void transition.finished.then(settleResize, settleResize);
        }
        return;
      }
      fit.fit();
      const { rows, cols } = xterm;
      if (connected && (rows !== lastRows || cols !== lastCols)) {
        lastRows = rows;
        lastCols = cols;
        resizes = resizes.then(() => {
          if (!disposed) return current.current.resize(rows, cols);
        }).catch(report);
      }
    };

    const queueFit = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fitVisible);
    };

    const observer = new ResizeObserver(queueFit);
    observer.observe(element);
    fitVisible();
    lastRows = xterm.rows;
    lastCols = xterm.cols;

    const receive = (bytes: ArrayBuffer) => {
      if (!disposed) xterm.write(new Uint8Array(bytes));
    };
    const started = Promise.resolve().then(async () => {
      if (disposed) return;
      await current.current.connect(lastRows, lastCols, receive);
      if (!disposed) {
        connected = true;
        queueFit();
      }
    });
    void started.catch((error: unknown) => {
      if (!disposed) xterm.options.disableStdin = true;
      report(error);
    });

    const write = (data: string | (() => Promise<string>)) => {
      writes = writes.then(async () => {
        await started.catch(() => undefined);
        if (disposed || !connected) return;
        const input = typeof data === 'string' ? data : await data();
        if (!disposed && input) await current.current.write(input);
      }).catch(report);
    };

    const encodePaste = (text: string) => {
      if (!text) return '';
      pasteData = '';
      try {
        xterm.paste(text);
        return pasteData;
      } finally {
        pasteData = undefined;
      }
    };

    draftWriter.current = (text) => {
      if (xterm.options.disableStdin) return;
      write(() => Promise.resolve(encodePaste(text.replace(/[\x00-\x1f\x7f]+/g, ' '))));
    };

    xterm.onData((input) => {
      if (pasteData === undefined) write(input);
      else pasteData += input;
    });
    xterm.attachCustomKeyEventHandler((event) => {
      if (event.type !== 'keydown' || event.isComposing) return true;
      const key = event.key.toLowerCase();
      const clipboard = isMac
        ? event.metaKey && !event.ctrlKey && !event.altKey
        : event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey;

      if (clipboard && key === 'c' && xterm.hasSelection()) {
        event.preventDefault();
        void current.current.clipboard.write(xterm.getSelection()).catch(report);
        return false;
      }
      const imageShortcut = isMac && current.current.codex && event.metaKey && event.ctrlKey && !event.altKey && !event.shiftKey;
      if (key === 'v' && imageShortcut) {
        event.preventDefault();
        write('\x16');
        return false;
      }
      if (clipboard && key === 'v') {
        event.preventDefault();
        write(async () => {
          const { codex, clipboard } = current.current;
          if (isMac && codex && await clipboard.hasImage?.()) return '\x16';
          const text = await clipboard.read();
          if (disposed || !text) return '';
          // Reserve this position in the input stream before reading the clipboard.
          return encodePaste(text);
        });
        return false;
      }

      const multiline = current.current.multilineKey;
      if (event.key === 'Enter' && !event.metaKey && !event.ctrlKey && (
        (multiline === 'shift' && event.shiftKey && !event.altKey) ||
        (multiline === 'option' && event.altKey && !event.shiftKey)
      )) {
        event.preventDefault();
        // Codex's default editor.insert_newline includes Ctrl+J.
        write('\n');
        return false;
      }

      return true;
    });

    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      observer.disconnect();
      draftWriter.current = null;
      terminal.current = null;
      xterm.dispose();
    };
  }, []);

  useEffect(() => {
    if (props.visible && props.focusRequest !== undefined && props.focusRequest !== lastFocus.current) {
      lastFocus.current = props.focusRequest;
      terminal.current?.focus();
    }
  }, [props.focusRequest, props.visible]);

  return (
    <div
      aria-label="Terminal"
      className="terminal-host"
      hidden={!props.visible}
      ref={host}
      style={{ width: '100%', height: '100%', overflow: 'hidden' }}
    />
  );
}
