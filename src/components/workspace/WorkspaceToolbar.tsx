import { useEffect, useRef, useState } from 'react';
import type { FocusEvent, KeyboardEvent } from 'react';
import { Check, ChevronDown, FolderOpen, Globe, History, LayoutGrid, Monitor, MonitorOff, PanelLeft, PanelRight, Plus, Settings, Smartphone, SquareStack } from 'lucide-react';
import type { Config, ShutdownStatus } from '../../shared/types/workspace';
import { FolderActions, type FolderActionsProps } from './FolderActions';
import { ShutdownControl } from './ShutdownControl';
import { useKeepAwake } from '../../hooks/useKeepAwake';
import { Presence } from '../motion/Presence';
import { AppUpdate } from './AppUpdate';
import logo from '../../shared/assets/comarchy.svg';

export const hasNativeTitlebarOverlay = /Mac/.test(navigator.platform);

type Picker = 'folders' | 'layout';

interface WorkspaceToolbarProps {
  sidebarHidden: boolean;
  folders: FolderActionsProps;
  layout: Config['layout'];
  gridSize: string;
  browserOpen: boolean;
  onToggleBrowser?: () => void;
  hasHistory: boolean;
  onToggleSidebar: () => void;
  onHistory: () => void;
  onLayout: (layout: Config['layout']) => void;
  onNewSession: (() => void) | undefined;
  showAndroid: boolean;
  androidOpen: boolean;
  onToggleAndroid?: () => void;
  agentOpen: boolean;
  onToggleAgent: () => void;
  onSettings: () => void;
  shutdown: ShutdownStatus | undefined;
  shutdownPending: boolean;
  onToggleShutdown: () => void;
}

export function WorkspaceToolbar({
  sidebarHidden, folders, layout, gridSize, hasHistory,
  onToggleSidebar, onHistory, onLayout, onNewSession, agentOpen, onToggleAgent, onSettings,
  showAndroid, androidOpen, onToggleAndroid, browserOpen, onToggleBrowser,
  shutdown, shutdownPending, onToggleShutdown,
}: WorkspaceToolbarProps) {
  const keepAwake = useKeepAwake();
  const [picker, setPicker] = useState<Picker | null>(null);
  const foldersTrigger = useRef<HTMLButtonElement>(null);
  const layoutTrigger = useRef<HTMLButtonElement>(null);
  const trigger = picker === 'folders' ? foldersTrigger : layoutTrigger;

  useEffect(() => {
    if (!picker) return;
    function dismiss(event: PointerEvent) {
      const group = trigger.current?.parentElement;
      if (event.target instanceof Node && !group?.contains(event.target)) setPicker(null);
    }
    document.addEventListener('pointerdown', dismiss, true);
    return () => document.removeEventListener('pointerdown', dismiss, true);
  }, [picker, trigger]);

  function dismissOnBlur(event: FocusEvent<HTMLDivElement>) {
    if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) setPicker(null);
  }

  function dismissOnEscape(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key !== 'Escape' || !picker) return;
    event.preventDefault();
    event.stopPropagation();
    trigger.current?.focus();
    setPicker(null);
  }

  function toggle(next: Picker, button: HTMLButtonElement) {
    button.focus();
    setPicker(picker === next ? null : next);
  }

  function choose(action: () => void) {
    trigger.current?.focus();
    setPicker(null);
    action();
  }

  const LayoutIcon = layout === 'tabs' ? SquareStack : LayoutGrid;
  const layoutLabel = layout === 'tabs' ? 'Tabs' : gridSize;
  const sidebarLabel = sidebarHidden ? 'Show sidebar' : 'Hide sidebar';

  return <header className="window-toolbar" data-tauri-drag-region="true" aria-label="Workspace controls"
    data-android-available={showAndroid}>
    <div className="toolbar-navigation">
      <img className="toolbar-logo" src={logo} alt="Comarchy" draggable={false} data-tauri-drag-region="true" />
      <button type="button" className="icon-button" title={sidebarLabel} aria-label={sidebarLabel}
        aria-expanded={!sidebarHidden} onClick={onToggleSidebar}><PanelLeft /></button>
      <AppUpdate />
    </div>
    <div className="toolbar-actions">
      <div className="folders-picker" onBlur={folders.busy ? undefined : dismissOnBlur} onKeyDown={dismissOnEscape}>
        <button ref={foldersTrigger} type="button" className="text-button toolbar-picker"
          aria-label="Folders" aria-expanded={picker === 'folders'} aria-controls={picker === 'folders' ? 'toolbar-folders' : undefined}
          onClick={(event) => toggle('folders', event.currentTarget)}>
          <FolderOpen /><span>Folders</span><ChevronDown className="toolbar-chevron" />
        </button>
        <Presence open={picker === 'folders'} variant="popover" id="toolbar-folders" className="toolbar-popover folder-options" role="group" aria-label="Folder actions">
          <FolderActions {...folders} onOpenFolder={() => choose(folders.onOpenFolder)} onClone={async (url) => {
            const cloned = await folders.onClone(url);
            if (cloned) setPicker((current) => current === 'folders' ? null : current);
            return cloned;
          }} />
        </Presence>
      </div>
      <div className="toolbar-slot toolbar-history" data-available={hasHistory} inert={!hasHistory}>
        <button type="button" className="icon-button" title="History" aria-label="History"
          onClick={(event) => { event.currentTarget.focus({ preventScroll: true }); onHistory(); }}><History /></button>
      </div>
      <div className="layout-picker toolbar-slot" data-available="true" onBlur={dismissOnBlur} onKeyDown={dismissOnEscape}>
        <button ref={layoutTrigger} type="button" className="layout-select text-button toolbar-picker" title="Terminal layout"
          aria-label="Terminal layout" aria-expanded={picker === 'layout'} aria-controls={picker === 'layout' ? 'toolbar-layouts' : undefined}
          onClick={(event) => toggle('layout', event.currentTarget)}>
          <LayoutIcon /><span key={layoutLabel} className="toolbar-layout-size">{layoutLabel}</span><ChevronDown className="toolbar-chevron" />
        </button>
        <Presence open={picker === 'layout'} variant="popover" id="toolbar-layouts" className="toolbar-popover layout-options" role="group" aria-label="Terminal layouts">
          {([
            ['wide', 'Grid · 3 × 2 Wide'],
            ['tall', 'Grid · 2 × 3 Tall'],
            ['tabs', 'Tab view'],
          ] as const).map(([preset, label]) => <button key={preset} type="button" aria-pressed={layout === preset}
            onClick={() => choose(() => onLayout(preset))}>
            {label}
            <Check className="toolbar-check" aria-hidden="true" />
          </button>)}
        </Presence>
      </div>
      {onToggleBrowser && <button id="workspace-browser-toggle" type="button" className="icon-button"
        title="Browser" aria-label="Browser" aria-expanded={browserOpen} aria-controls="workspace-browser"
        onClick={onToggleBrowser}><Globe /></button>}
      {keepAwake.supported && <button type="button" className="icon-button toolbar-awake"
        aria-label="Keep screen awake" aria-pressed={keepAwake.enabled} disabled={keepAwake.pending}
        title={keepAwake.error || 'Keep screen awake while Comarchy is focused'}
        onClick={() => void keepAwake.toggle()}>{keepAwake.enabled ? <Monitor /> : <MonitorOff />}</button>}
      {keepAwake.error && <span className="toolbar-awake-error" role="status">{keepAwake.error}</span>}
      {shutdown && <ShutdownControl status={shutdown} pending={shutdownPending} onToggle={onToggleShutdown} />}
      <button type="button" className="icon-button" title="Settings" aria-label="Settings"
        onClick={(event) => { event.currentTarget.focus({ preventScroll: true }); onSettings(); }}><Settings /></button>
      <div className="toolbar-slot toolbar-session" data-available={!!onNewSession} inert={!onNewSession}>
        <button type="button" className="primary toolbar-new-session" title="New session" aria-label="New session"
          onClick={(event) => { event.currentTarget.focus({ preventScroll: true }); onNewSession?.(); }}><Plus /><span>New session</span></button>
      </div>
      {showAndroid && <button id="android-preview-toggle" type="button" className="text-button toolbar-android"
        title="Android preview" aria-label="Android preview" aria-expanded={androidOpen}
        aria-controls={androidOpen ? 'android-preview' : undefined} disabled={!onToggleAndroid} onClick={onToggleAndroid}>
        <Smartphone /><span>Android</span>
      </button>}
      <button id="comarchy-agent-toggle" type="button" className="text-button toolbar-agent" title="Comarchy Agent"
        aria-label="Comarchy Agent" aria-expanded={agentOpen} aria-controls="comarchy-agent-panel" onClick={onToggleAgent}>
        <PanelRight /><span>Comarchy Agent</span>
      </button>
    </div>
  </header>;
}
