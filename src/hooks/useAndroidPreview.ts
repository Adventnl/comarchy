import { useCallback, useEffect, useRef, useState } from 'react';
import { androidPreviewConnector } from '../connectors/androidPreviewConnector';
import { desktopConnector } from '../connectors/desktopConnector';
import type { AndroidInput, AndroidLaunch, AndroidProject, AndroidStatus } from '../shared/types/androidPreview';

export function useAndroidProjects(id?: string, cwd?: string) {
  const [match, setMatch] = useState<{ id: string; cwd?: string; projects: AndroidProject[] }>();
  useEffect(() => {
    if (!id) return;
    let current = true;
    void androidPreviewConnector.projects(id).then((projects) => {
      if (current) setMatch({ id, cwd, projects });
    }, () => {
      if (current) setMatch(undefined);
    });
    return () => { current = false; };
  }, [id, cwd]);
  return match?.id === id && match?.cwd === cwd ? match?.projects : undefined;
}

export function useAndroidRequest() {
  const [id, setId] = useState<string>();
  useEffect(() => {
    let mounted = true;
    const take = () => {
      void androidPreviewConnector.takeRequest().then((id) => {
        if (mounted && id) setId(id);
      }, () => {});
    };
    const listening = androidPreviewConnector.onRequest(take);
    void listening.then(take, () => {});
    return () => {
      mounted = false;
      void listening.then((unlisten) => unlisten(), () => {});
    };
  }, []);
  return [id, setId] as const;
}

export function useAndroidDevices(id: string, project: string | null) {
  const [result, setResult] = useState<{ project: string | null; devices: string[]; error?: string }>();
  const [attempt, refresh] = useState(0);
  useEffect(() => {
    let mounted = true;
    void androidPreviewConnector.devices(id, project).then((devices) => {
      if (mounted) setResult({ project, devices });
    }, (error) => {
      if (mounted) setResult({ project, devices: [], error: String(error) });
    });
    return () => { mounted = false; };
  }, [id, project, attempt]);
  return { result: result?.project === project ? result : undefined, refresh: () => {
    setResult(undefined);
    refresh((value) => value + 1);
  } };
}

export function useAndroidLog(id: string, tab: 'device' | 'build' | 'logcat') {
  const [result, setResult] = useState<{ tab: typeof tab; text: string }>();
  useEffect(() => {
    if (tab === 'device') return;
    let mounted = true;
    let timer: number;
    async function read() {
      try {
        const text = await androidPreviewConnector.log(id, tab === 'logcat');
        if (mounted) setResult({ tab, text });
      } catch (error) {
        if (mounted) setResult({ tab, text: String(error) });
      } finally {
        if (mounted) timer = window.setTimeout(read, 1200);
      }
    }
    void read();
    return () => {
      mounted = false;
      window.clearTimeout(timer);
    };
  }, [id, tab]);
  return result?.tab === tab ? result.text : undefined;
}

export function useAndroidPreview(id: string) {
  const [status, setStatus] = useState<AndroidStatus | null>();
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const actions = useRef(Promise.resolve());
  const queuedMove = useRef<{ input: Extract<AndroidInput, { kind: 'touch' }> }>(undefined);

  const read = useCallback(async () => {
    const update = await androidPreviewConnector.read(id);
    setStatus((previous) => previous?.token === update?.token && previous?.phase === update?.phase
      && previous?.display === update?.display && previous?.message === update?.message && previous !== undefined ? previous : update);
  }, [id]);

  useEffect(() => {
    let active = true;
    let timer: number;
    async function poll() {
      try {
        await read();
      } catch (reason) {
        if (active) setError(String(reason));
      } finally {
        if (active) timer = window.setTimeout(poll, 250);
      }
    }
    void poll();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [read]);

  async function run(action: () => Promise<void>) {
    setError('');
    setPending(true);
    try {
      await action();
      await read();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setPending(false);
    }
  }

  const token = status?.token;
  const send = useCallback((input: AndroidInput) => {
    if (!token) return;
    const sendInput = async (event: AndroidInput) => {
      try {
        await androidPreviewConnector.input(id, token, event);
      } catch (reason) {
        setError(String(reason));
      }
    };
    if (input.kind === 'touch' && input.action === 'move') {
      if (queuedMove.current) {
        queuedMove.current.input = input;
        return;
      }
      const move = { input };
      queuedMove.current = move;
      actions.current = actions.current.then(() => {
        if (queuedMove.current === move) queuedMove.current = undefined;
        return sendInput(move.input);
      });
    } else {
      queuedMove.current = undefined;
      actions.current = actions.current.then(() => sendInput(input));
    }
  }, [id, token]);

  return { status, error, pending, send,
    chooseApk: () => desktopConnector.choose({ filters: [{ name: 'Android APK', extensions: ['apk'] }] }),
    start: (launch: AndroidLaunch) => run(() => androidPreviewConnector.start(id, launch)),
    stop: () => run(() => androidPreviewConnector.stop(id)),
  };
}
