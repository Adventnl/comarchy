import { useEffect, useRef, useState, type CSSProperties, type PointerEvent } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, Maximize2, Minimize2, Play, RotateCw, Smartphone, Square, X } from 'lucide-react';
import { useAndroidDevices, useAndroidLog, useAndroidPreview } from '../../hooks/useAndroidPreview';
import { useAndroidVideo } from '../../hooks/useAndroidVideo';
import type { AndroidInput, AndroidProject } from '../../shared/types/androidPreview';

const keyNames: Readonly<Record<string, string>> = {
  Escape: 'BACK', Backspace: 'DEL', Delete: 'FORWARD_DEL', Enter: 'ENTER', Tab: 'TAB',
  ArrowUp: 'DPAD_UP', ArrowDown: 'DPAD_DOWN', ArrowLeft: 'DPAD_LEFT', ArrowRight: 'DPAD_RIGHT',
  Home: 'MOVE_HOME', End: 'MOVE_END', PageUp: 'PAGE_UP', PageDown: 'PAGE_DOWN', ' ': 'SPACE',
};

function AndroidScreen({ id, token, enabled, send }: {
  id: string;
  token: string;
  enabled: boolean;
  send: (event: AndroidInput) => void;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const keyboard = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const [attempt, setAttempt] = useState(0);
  const { size, error } = useAndroidVideo(id, token, canvas, attempt);
  const gesture = useRef<{ id: number; position: { x: number; y: number; width: number; height: number } }>(undefined);

  useEffect(() => () => {
    if (gesture.current) send({ kind: 'touch', action: 'cancel', ...gesture.current.position });
  }, [send]);

  function locate(event: PointerEvent<HTMLCanvasElement>) {
    const bounds = event.currentTarget.getBoundingClientRect();
    const { width, height } = event.currentTarget;
    const pixel = (value: number, origin: number, display: number, actual: number) =>
      Math.max(0, Math.min(actual - 1, Math.floor((value - origin) * actual / display)));
    return {
      x: pixel(event.clientX, bounds.left, bounds.width, width),
      y: pixel(event.clientY, bounds.top, bounds.height, height),
      width, height,
    };
  }

  function finish(event: PointerEvent<HTMLCanvasElement>, cancelled = false) {
    const current = gesture.current;
    if (current?.id !== event.pointerId) return;
    gesture.current = undefined;
    const position = cancelled ? current.position : locate(event);
    send({ kind: 'touch', action: cancelled ? 'cancel' : 'up', ...position });
  }

  function type(field: HTMLTextAreaElement) {
    if (enabled && field.value) send({ kind: 'text', text: field.value });
    field.value = '';
  }

  const ratio = size ? size.width / size.height : 0.45;
  return <div className="android-handset" data-display={!!size && !error} style={{ '--android-ratio': ratio } as CSSProperties}>
    <canvas ref={canvas} className="android-display" aria-label="Live Android display"
      onPointerDown={(event) => {
        if (!enabled || !size || error || event.button !== 0 || gesture.current) return;
        event.preventDefault();
        keyboard.current?.focus({ preventScroll: true });
        event.currentTarget.setPointerCapture(event.pointerId);
        const position = locate(event);
        gesture.current = { id: event.pointerId, position };
        send({ kind: 'touch', action: 'down', ...position });
      }}
      onPointerMove={(event) => {
        if (gesture.current?.id !== event.pointerId) return;
        const position = locate(event);
        gesture.current.position = position;
        send({ kind: 'touch', action: 'move', ...position });
      }}
      onPointerUp={finish}
      onPointerCancel={(event) => finish(event, true)}
      onLostPointerCapture={(event) => finish(event, true)}
      onContextMenu={(event) => {
        event.preventDefault();
        if (enabled && size) send({ kind: 'key', key: 'BACK' });
      }} />
    {error ? <div className="android-screen-status" role="alert">
      <p>{error}</p><button onClick={() => setAttempt((current) => current + 1)}>Reconnect</button>
    </div> : !size && <p className="android-screen-status" role="status">Connecting display…</p>}
    <textarea ref={keyboard} aria-label="Android display keyboard" disabled={!enabled || !size || !!error}
      onChange={(event) => { if (!composing.current) type(event.currentTarget); }}
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={(event) => { composing.current = false; type(event.currentTarget); }}
      onKeyDown={(event) => {
        if (composing.current || event.altKey || event.ctrlKey || event.metaKey || (event.key === 'Tab' && event.shiftKey)) return;
        const key = keyNames[event.key];
        if (!key) return;
        event.preventDefault();
        send({ kind: 'key', key });
      }} />
  </div>;
}

export function AndroidPreview({ id, name, projects, toolsHost, onHide, onResize }: {
  id: string;
  name: string;
  projects: AndroidProject[];
  toolsHost: HTMLElement | null;
  onHide: () => void;
  onResize: (width: number) => void;
}) {
  const panel = useRef<HTMLElement>(null);
  const split = useRef<{ width: number; x: number }>(undefined);
  const log = useRef<HTMLPreElement>(null);
  const followLog = useRef(true);
  const [tab, setTab] = useState<'device' | 'build' | 'logcat'>('device');
  const [expanded, expandTools] = useState(false);
  const [project, setProject] = useState(projects[0]?.path ?? '');
  const modules = projects.find((item) => item.path === project)?.modules ?? [];
  const [selectedModule, setModule] = useState(modules[0]);
  const module = selectedModule && modules.includes(selectedModule) ? selectedModule : modules[0];
  const [variant, setVariant] = useState('debug');
  const [apk, setApk] = useState('');
  const [pickerError, setPickerError] = useState('');
  const usingApk = !!apk || !projects.length;
  const [live, setLive] = useState(true);
  const [selectedDevice, setDevice] = useState('');
  const { result, refresh } = useAndroidDevices(id, usingApk ? null : project);
  const { status, error, pending, start, stop, send, chooseApk } = useAndroidPreview(id);
  const output = useAndroidLog(id, tab);
  const device = result?.devices.includes(selectedDevice) ? selectedDevice
    : status?.avd && result?.devices.includes(status.avd) ? status.avd : result?.devices[0] ?? '';
  const phase = status?.phase;
  const ready = !!status?.display && phase !== 'stopping';
  const canReload = phase === 'running' || phase === 'buildFailed';
  const active = !!phase && phase !== 'stopped' && phase !== 'failed';
  const progress = phase === 'starting' ? 'Booting Android…'
    : phase === 'building' ? 'Preparing app…'
      : phase === 'reloading' ? 'Updating app…'
        : phase === 'stopping' ? 'Stopping device…' : '';

  useEffect(() => {
    if (log.current && followLog.current) log.current.scrollTop = log.current.scrollHeight;
  }, [output, tab]);

  async function pickApk() {
    setPickerError('');
    try {
      const file = await chooseApk();
      if (typeof file === 'string') setApk(file);
    } catch (reason) {
      setPickerError(String(reason));
    }
  }

  return <aside ref={panel} id="android-preview" className="android-preview" aria-label="Android device">
    <div className="android-resizer" role="separator" aria-label="Resize device pane" aria-orientation="vertical" tabIndex={0}
      onPointerDown={(event) => {
        if (event.button !== 0 || !panel.current) return;
        split.current = { width: panel.current.clientWidth, x: event.clientX };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        if (split.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
          onResize(split.current.width + split.current.x - event.clientX);
        }
      }}
      onLostPointerCapture={() => { split.current = undefined; }}
      onKeyDown={(event) => {
        if (!panel.current || !['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
        event.preventDefault();
        onResize(panel.current.clientWidth + (event.key === 'ArrowLeft' ? 24 : -24));
      }} />
    <header className="android-header">
      <Smartphone aria-hidden="true" />
      <h2 title={name}>Android <span>{active && status?.avd ? '· ' + status.avd : '· ' + name}</span></h2>
      {active && <>
        <button className="icon-button" type="button" title="Reload app" aria-label="Reload app" disabled={!canReload}
          onClick={() => send({ kind: 'reload' })}><RotateCw /></button>
        <button className="icon-button" type="button" title="Stop device" aria-label="Stop device" disabled={pending || phase === 'stopping'}
          onClick={() => { void stop(); }}><Square /></button>
      </>}
      <button className="icon-button" type="button" title="Hide Android" aria-label="Hide Android" onClick={onHide}><X /></button>
    </header>
    <nav className="android-tabs" aria-label="Android tools">
      {(['device', 'build', 'logcat'] as const).map((view) => <button key={view} type="button"
        className="text-button" aria-pressed={tab === view}
        onClick={() => { followLog.current = true; setTab(view); }}>
        {{ device: 'Device', build: 'Build', logcat: 'Logcat' }[view]}
      </button>)}
    </nav>
    {(pickerError || error || status?.message) && <p className="android-error" role="alert">{pickerError || error || status?.message}</p>}
    {!active && status !== undefined && <form className="android-launch" onSubmit={(event) => {
      event.preventDefault();
      if (!device) return;
      if (apk) void start({ apk, live, avd: device });
      else if (module) void start({ project, module, variant: variant.trim(), live, avd: device });
    }}>
      {!usingApk && projects.length > 1 && <label>Project<select value={project} onChange={(event) => setProject(event.target.value)}>
        {projects.map(({ path }) => <option key={path} value={path}>{path || 'Checkout root'}</option>)}
      </select></label>}
      <label>Virtual device<select value={device} disabled={!result?.devices.length} onChange={(event) => setDevice(event.target.value)}>
        {!result?.devices.length && <option value="">{result ? 'No devices' : 'Finding devices…'}</option>}
        {result?.devices.map((avd) => <option key={avd}>{avd}</option>)}
      </select></label>
      {result && !result.devices.length && <div className="android-setup">
        <p>{result.error || 'Create a virtual device in Android Studio’s Device Manager.'}</p>
        <button type="button" onClick={refresh}>Refresh devices</button>
      </div>}
      {!usingApk && modules.length > 1 && <label>Module<select value={module} onChange={(event) => setModule(event.target.value)}>
        {modules.map((item) => <option key={item}>{item}</option>)}
      </select></label>}
      {!usingApk && <label>Build variant<input value={variant} onChange={(event) => setVariant(event.target.value)} required maxLength={80} /></label>}
      <div className="android-setup">
        <button type="button" onClick={() => { void pickApk(); }}>Choose APK</button>
        {apk && <span title={apk}>{apk.split(/[/\\]/).pop()}</span>}
        {apk && !!projects.length && <button type="button" onClick={() => setApk('')}>Use Gradle</button>}
      </div>
      <div className="android-launch-actions">
        <label className="android-live"><input type="checkbox" checked={live} onChange={(event) => setLive(event.target.checked)} /> {usingApk ? 'Reload on APK change' : 'Rebuild on save'}</label>
        <button type="submit" className="primary" disabled={pending || !(apk || module) || !device}><Play /> Run</button>
      </div>
    </form>}
    {(active || status === undefined) && <div className="android-stage">
      {status?.display && <AndroidScreen key={status.token} id={id} token={status.token} enabled={ready} send={send} />}
      {!status?.display && <div className="android-handset android-boot" aria-hidden="true"><Smartphone /></div>}
    </div>}
    {active && <footer className="android-controls">
      <div className="android-navigation">
        <button className="icon-button" type="button" title="Back" aria-label="Android Back" disabled={!ready} onClick={() => send({ kind: 'key', key: 'BACK' })}><ArrowLeft /></button>
      </div>
      <span role="status">{progress}</span>
      <button className="icon-button" type="button" title="Rotate device" aria-label="Rotate device" disabled={!ready}
        onClick={() => send({ kind: 'rotate' })}><Smartphone className="android-rotate" /></button>
    </footer>}
    {toolsHost && tab !== 'device' && createPortal(<section className="android-devtools" data-expanded={expanded}
      aria-label="Android development tools">
      <header className="android-header">
        <h2>{tab === 'build' ? 'Build output' : 'Logcat'}</h2>
        <button type="button" className="icon-button" aria-label={expanded ? 'Restore Android tools' : 'Expand Android tools'}
          title={expanded ? 'Restore' : 'Expand'} onClick={() => expandTools(!expanded)}>
          {expanded ? <Minimize2 /> : <Maximize2 />}
        </button>
        <button type="button" className="icon-button" aria-label="Close Android tools" title="Close"
          onClick={() => {
            setTab('device');
            panel.current?.querySelector<HTMLButtonElement>('.android-tabs button')?.focus();
          }}><X /></button>
      </header>
      <pre ref={log} className="android-log" tabIndex={0} aria-label={tab === 'build' ? 'Build output' : 'App logcat'}
        onScroll={(event) => {
          const node = event.currentTarget;
          followLog.current = node.scrollHeight - node.clientHeight - node.scrollTop < 32;
        }}>{output || (tab === 'build' ? 'Run an app to see build output.' : 'App logs appear after launch.')}</pre>
    </section>, toolsHost)}
  </aside>;
}
