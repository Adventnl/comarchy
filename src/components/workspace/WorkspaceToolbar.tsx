import { useEffect, useRef, useState } from 'react';
import type { FocusEvent, KeyboardEvent } from 'react';
import { Check, ChevronDown, FolderOpen, History, LayoutGrid, Moon, PanelLeft, Plus, Settings } from 'lucide-react';
import type { Config, Repository, ShutdownStatus } from '../../shared/types/workspace';
import { FolderActions, type FolderActionsProps } from './FolderActions';

export const hasNativeTitlebarOverlay = /Mac/.test(navigator.platform);

type Picker = 'folders' | 'layout';

interface WorkspaceToolbarProps {
  sidebarHidden: boolean;
  folders: FolderActionsProps;
  layout: Config['layout'];
  gridSize: string | undefined;
  historyRepo: Repository | undefined;
  onToggleSidebar: () => void;
  onHistory: () => void;
  onLayout: (layout: Config['layout']) => void;
  onNewSession: (() => void) | undefined;
  onSettings: () => void;
  shutdown: ShutdownStatus | undefined;
  shutdownPending: boolean;
  onToggleShutdown: () => void;
}

export function WorkspaceToolbar({
  sidebarHidden, folders, layout, gridSize, historyRepo,
  onToggleSidebar, onHistory, onLayout, onNewSession, onSettings,
  shutdown, shutdownPending, onToggleShutdown,
}: WorkspaceToolbarProps) {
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

  const sidebarLabel = sidebarHidden ? 'Show sidebar' : 'Hide sidebar';
  const shutdownArmed = shutdown && shutdown.phase !== 'off' && shutdown.phase !== 'failed';
  const shutdownDetail = shutdown?.phase === 'preparing' ? 'Permission…'
    : shutdown?.phase === 'waiting' ? shutdown.active ? `${shutdown.active} running` : 'Checking terminals…'
    : shutdown?.phase === 'blocked' ? 'Status unknown'
    : shutdown?.phase === 'countdown' ? `${shutdown.seconds}s`
    : '';
  const historyLabel = historyRepo ? 'Previous sessions in ' + historyRepo.name : 'Previous sessions';

  return <header className="window-toolbar" data-tauri-drag-region="true" aria-label="Workspace controls">
    <div className="toolbar-navigation">
      <button type="button" className="icon-button" title={sidebarLabel} aria-label={sidebarLabel}
        aria-expanded={!sidebarHidden} onClick={onToggleSidebar}><PanelLeft /></button>
    </div>
    <div className="toolbar-actions">
      <div className="folders-picker" onBlur={folders.busy ? undefined : dismissOnBlur} onKeyDown={dismissOnEscape}>
        <button ref={foldersTrigger} type="button" className="text-button toolbar-picker"
          aria-expanded={picker === 'folders'} aria-controls={picker === 'folders' ? 'toolbar-folders' : undefined}
          onClick={(event) => toggle('folders', event.currentTarget)}>
          <FolderOpen /><span>Folders</span><ChevronDown className="toolbar-chevron" />
        </button>
        {picker === 'folders' && <div id="toolbar-folders" className="toolbar-popover folder-options" role="group" aria-label="Folder actions">
          <FolderActions {...folders} onOpenFolder={() => choose(folders.onOpenFolder)} onClone={async (url) => {
            const cloned = await folders.onClone(url);
            if (cloned) setPicker((current) => current === 'folders' ? null : current);
            return cloned;
          }} />
        </div>}
      </div>
      {historyRepo && <button type="button" className="icon-button" title={historyLabel} aria-label={historyLabel}
        onClick={onHistory}><History /></button>}
      {gridSize && <div className="layout-picker" onBlur={dismissOnBlur} onKeyDown={dismissOnEscape}>
        <button ref={layoutTrigger} type="button" className="layout-select text-button toolbar-picker" title="Terminal layout"
          aria-label="Terminal layout" aria-expanded={picker === 'layout'} aria-controls={picker === 'layout' ? 'toolbar-layouts' : undefined}
          onClick={(event) => toggle('layout', event.currentTarget)}>
          <LayoutGrid /><span>{gridSize}</span><ChevronDown className="toolbar-chevron" />
        </button>
        {picker === 'layout' && <div id="toolbar-layouts" className="toolbar-popover layout-options" role="group" aria-label="Terminal layouts">
          {(['wide', 'tall'] as const).map((preset) => <button key={preset} type="button" aria-pressed={layout === preset}
            onClick={() => choose(() => onLayout(preset))}>
            {preset === 'wide' ? '3 × 2 · Wide' : '2 × 3 · Tall'}
            {layout === preset && <Check className="toolbar-check" />}
          </button>)}
        </div>}
      </div>}
      {shutdown && <button type="button" className="text-button shutdown-toggle"
        aria-label="Shut down when idle" aria-pressed={!!shutdownArmed}
        aria-describedby={shutdownDetail ? "shutdown-status-label" : undefined}
        title={shutdown.phase === 'blocked' ? 'Close terminals with unknown status to continue' : shutdownArmed ? 'Cancel shutdown' : undefined}
        disabled={shutdownPending || shutdown.phase === 'requested'} onClick={onToggleShutdown}>
        <Moon />
        <span>{shutdown.phase === 'requested' ? 'Shutting down…' : shutdownArmed ? <>Cancel<span className="shutdown-action-suffix"> shutdown</span></> : 'Shut down when idle'}</span>
        {shutdownDetail && <span className="shutdown-detail" id="shutdown-status-label">{shutdownDetail}</span>}
      </button>}
      <button type="button" className="icon-button" title="Settings" aria-label="Settings" onClick={onSettings}><Settings /></button>
      {onNewSession && <button type="button" className="primary toolbar-new-session" onClick={onNewSession}><Plus /> New session</button>}
    </div>
  </header>;
}
