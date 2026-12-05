import { useCallback, useEffect, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { codexConnector } from '../connectors/codexConnector';
import { desktopConnector } from '../connectors/desktopConnector';
import { terminalConnector } from '../connectors/terminalConnector';
import { watchCheckout } from '../services/checkoutService';
import type { LaunchMode, LaunchRequest, LiveState, Session, Tab } from '../shared/types/workspace';
import { statusLabel } from '../shared/utils/workspace';

interface PanelState {
  session: Session;
  request: LaunchRequest | undefined;
  live: LiveState | undefined;
  visible: boolean;
  plainFolder?: boolean;
  terminalFocus?: number;
  composing: boolean;
  codexPath: string;
  onLaunch: (mode: LaunchMode, threadId?: string | null) => void;
  onLaunchSettled: (message?: string) => void;
  onComposer: () => void;
}

export function useSessionPanel({ session, request, live, visible, plainFolder, terminalFocus, composing, codexPath, onLaunch, onLaunchSettled, onComposer }: PanelState) {
  const [tab, setTab] = useState<Tab>('Terminal');
  const [branch, setBranch] = useState<string | null>(null);
  const [error, setError] = useState('');
  const [readyKey, setReady] = useState<string>();
  const status = live?.status ?? 'idle';
  const thread = live?.threadId ?? null;
  const id = session.id;
  const launchKey = request?.key;
  const launchMode = request?.mode;
  const launchThread = request?.threadId;
  const shouldFork = request?.fork;

  useEffect(() => { if (composing) setTab('Terminal'); }, [composing]);
  useEffect(() => { if (terminalFocus !== undefined) setTab('Terminal'); }, [terminalFocus]);

  useEffect(() => {
    if (!visible || plainFolder) return;
    let disposed = false;
    let revision = 0;
    const refresh = () => {
      const request = ++revision;
      void checkoutConnector.branch(session.cwd)
        .then((value) => { if (!disposed && revision === request) setBranch(value); })
        .catch(() => { if (!disposed && revision === request) setBranch(null); });
    };
    refresh();
    const stop = watchCheckout(session.cwd, refresh, (reason) => console.error(reason));
    return () => { disposed = true; stop(); };
  }, [session.cwd, visible, plainFolder]);

  const connect = useCallback((rows: number, cols: number, onData: (data: ArrayBuffer) => void) => {
    if (!launchKey || !launchMode) return Promise.reject(new Error('Start a terminal first.'));
    setError('');
    return terminalConnector.start(id, launchKey, launchMode, launchThread ?? null, shouldFork ?? false, rows, cols, onData)
      .then(() => {
        setReady(launchKey);
        onLaunchSettled();
      }, (reason) => {
        onLaunchSettled(String(reason));
        throw reason;
      });
  }, [id, launchKey, launchMode, launchThread, shouldFork, onLaunchSettled]);

  const write = useCallback((data: string) => launchKey ? terminalConnector.write(launchKey, data) : Promise.reject(new Error('Start a terminal first.')), [launchKey]);
  const resize = useCallback((rows: number, cols: number) => launchKey ? terminalConnector.resize(launchKey, rows, cols) : Promise.reject(new Error('Start a terminal first.')), [launchKey]);
  const report = useCallback((reason: unknown) => setError(String(reason)), []);
  const start = (mode: LaunchMode, threadId?: string | null) => {
    setError('');
    setTab('Terminal');
    onLaunch(mode, threadId);
  };

  const isStopped = !request || live?.running === false || status === 'disconnected';
  const hasFailed = !!error || (status === 'error' && !live?.canCompose);
  const candidate = isStopped || error ? session.threadId : null;
  const resumeKey = visible && candidate ? JSON.stringify([id, candidate, session.cwd, codexPath, launchKey]) : null;
  const [resume, setResume] = useState<{ key: string; available: boolean }>();
  useEffect(() => {
    if (!resumeKey || !candidate) return;
    let disposed = false;
    const settle = (available: boolean) => { if (!disposed) setResume({ key: resumeKey, available }); };
    void codexConnector.canResume(id, candidate).then(settle, () => settle(false));
    return () => { disposed = true; };
  }, [id, candidate, resumeKey]);
  const checkingResume = !!resumeKey && resume?.key !== resumeKey;
  const resumeThread = resumeKey && resume?.key === resumeKey && resume.available ? candidate : null;
  const processLabel = !isStopped && status === 'idle' && request?.mode !== 'codex'
    ? request?.mode === 'setup' ? 'Setup' : 'Shell'
    : statusLabel[status];
  const editor = () => {
    if (tab !== 'Terminal') setTab('Terminal');
    if (readyKey === launchKey && request?.mode === 'codex') void write('\x07').catch(report);
  };
  const chooseComposer = () => { setTab('Terminal'); onComposer(); };

  return { tab, setTab, branch, error, readyKey, status, thread, resumeThread, checkingResume, launchKey, connect, write, resize, report, start, isStopped, hasFailed, processLabel, editor, chooseComposer,
    send: (text: string, threadId: string) => codexConnector.send(id, text, threadId),
    clipboard: { read: desktopConnector.readClipboard, write: desktopConnector.writeClipboard },
  };
}
