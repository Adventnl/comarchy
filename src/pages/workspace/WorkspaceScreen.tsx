import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';
import { ChevronRight, Ellipsis, FolderClosed, FolderGit2, FolderMinus, FolderPlus, GitBranch, GitFork, History, ListChecks, Plus, Settings, Trash2, X } from 'lucide-react';
import { SessionTabs } from '../../components/workspace/SessionTabs';
import { WorkspaceBrowser } from '../../components/workspace/WorkspaceBrowser';
import { Grid, terminalRows } from '../../components/workspace/SessionGrid';
import { FolderActions } from '../../components/workspace/FolderActions';
import { CloneProgress } from '../../components/workspace/CloneProgress';
import { CleanupDialog } from '../../components/workspace/CleanupDialog';
import { AgentPanel } from '../../components/workspace/AgentPanel';
import { AndroidPreview } from '../../components/workspace/AndroidPreview';
import { RepositoryRow } from '../../components/workspace/RepositoryRow';
import { hasNativeTitlebarOverlay, WorkspaceToolbar } from '../../components/workspace/WorkspaceToolbar';
import { SessionPanel, StatusDot } from '../../components/session/SessionPanel';
import { MoveSessionDialog, NameDialog, NewSessionDialog, PreferencesDialog, RepositoryDialog, WorktreeDialog } from '../../components/session/Dialogs';
import { HistoryDialog } from '../../components/session/HistoryDialog';
import { statusLabel } from '../../shared/utils/workspace';
import { fileName } from '../../shared/utils/files';
import { COMARCHY_AGENT_ID } from '../../shared/types/workspace';
import { useBrowserRequests } from '../../hooks/useWorkspaceBrowser';
import { useWorkspace } from '../../hooks/useWorkspace';
import { useAndroidProjects, useAndroidRequest } from '../../hooks/useAndroidPreview';
import type { AndroidProject } from '../../shared/types/androidPreview';
import { useShutdown } from '../../hooks/useShutdown';
import { Disclosure } from '../../components/motion/Disclosure';
import { Presence } from '../../components/motion/Presence';

export function WorkspaceScreen() {
  const { config, folderOperation, cloneOutput, dismissCloneOutput, cloneRepository, focusSession, focusTerminal, setMaximized, maximized: requestedMaximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, recent, selected, selectedRepo, selectedTerminals, clearTerminalSelection, update, refreshTrees, openOverlay, openFolder, editRepo, launch, addSession, closeSession, removeRepositories, removingRepositories, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, sessionViews, finishLaunch, reorderSession } = useWorkspace();
  const [repoSelection, setRepoSelection] = useState<{ workspaceId: string; ids: string[]; anchor?: string; active: boolean }>();
  const [collapsedWorkspace, setCollapsedWorkspace] = useState<string>();
  const [cleanup, setCleanup] = useState<{ workspaceId: string; ids: string[] }>();
  const [openBrowsers, setOpenBrowsers] = useState<ReadonlySet<string>>(() => new Set());
  const browserId = selected?.id ?? '';
  const openBrowserRequests = useCallback((ids: string[]) => {
    setAgentOpen(false);
    setAndroidTarget(undefined);
    setOpenBrowsers((previous) => new Set([...previous, ...ids]));
  }, []);
  useBrowserRequests(hasNativeTitlebarOverlay, openBrowserRequests);
  const [agentOpen, setAgentOpen] = useState(false);
  const [agentFocus, setAgentFocus] = useState(0);
  const [androidTarget, setAndroidTarget] = useState<{ id: string; cwd: string; projects: AndroidProject[] }>();
  const [androidWidth, setAndroidWidth] = useState<number>();
  const [androidToolsHost, setAndroidToolsHost] = useState<HTMLDivElement | null>(null);
  const [androidRequest, setAndroidRequest] = useAndroidRequest();
  const requestedSession = visible.find((session) => session.id === androidRequest);
  const requestedProjects = useAndroidProjects(requestedSession?.id, requestedSession?.cwd);
  useEffect(() => {
    if (!requestedSession || !requestedProjects) return;
    setAgentOpen(false);
    setAndroidTarget({ id: requestedSession.id, cwd: requestedSession.cwd, projects: requestedProjects });
    setAndroidRequest(undefined);
  }, [requestedSession, requestedProjects, setAndroidRequest]);
  const androidProjects = useAndroidProjects(selected?.id, selected?.cwd);
  const androidSession = visible.find((session) => session.id === androidTarget?.id && session.cwd === androidTarget.cwd);
  const browserOpen = openBrowsers.has(browserId) && !agentOpen && !androidSession;
  useEffect(() => {
    if (!config) return;
    const ids = new Set(config.sessions.map(({ id }) => id));
    setOpenBrowsers((previous) => {
      const next = new Set([...previous].filter((id) => !id || ids.has(id)));
      return next.size === previous.size ? previous : next;
    });
  }, [config]);
  const selectionButton = useRef<HTMLButtonElement>(null);
  const shutdown = useShutdown(hasNativeTitlebarOverlay, setError);
  const maximized = visible.some((session) => session.id === requestedMaximized) ? requestedMaximized : null;
  const shellClass = 'app-shell' + (hasNativeTitlebarOverlay ? ' native-titlebar-overlay' : '');
  const repoOrder = workspace?.repositories.map(({ id }) => id) ?? [];
  const selection = repoSelection?.workspaceId === workspace?.id ? repoSelection : undefined;
  const selecting = !!selection?.active && repoOrder.length > 0;
  useEffect(() => {
    if (!selecting || cleanup || overlay) return;
    function escape(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      setRepoSelection(undefined);
      selectionButton.current?.focus();
    }
    function escapeTerminal(event: KeyboardEvent) {
      if (event.key === 'Escape' && event.target instanceof Element && event.target.closest('.terminal-host') && !event.isComposing) {
        escape(event);
        if (event.defaultPrevented) event.stopPropagation();
      }
    }
    document.addEventListener('keydown', escape);
    document.addEventListener('keydown', escapeTerminal, true);
    return () => {
      document.removeEventListener('keydown', escape);
      document.removeEventListener('keydown', escapeTerminal, true);
    };
  }, [selecting, cleanup, overlay]);
  if (!config) return <div className={shellClass}>
    <header className="window-toolbar" data-tauri-drag-region="true" />
    <main className="load-screen">{error || 'Opening workspace…'}</main>
  </div>;
  const visibleOrder = new Map(visible.map((session, index) => [session.id, index]));
  const overlayRepo = overlay && 'repoId' in overlay ? workspace?.repositories.find((repo) => repo.id === overlay.repoId) : undefined;
  const moving = overlay?.type === 'move' ? visible.find((session) => session.id === overlay.sessionId) : undefined;
  const closeOverlay = () => setOverlay(undefined);
  const selectedRepos = repoOrder.filter((id) => selection?.ids.includes(id));
  const updateRepoSelection = (id: string, range: boolean, toggle: boolean) => {
    if (!workspace) return;
    setRepoSelection((previous) => {
      const current = previous?.workspaceId === workspace.id ? previous : undefined;
      const start = current?.anchor ? repoOrder.indexOf(current.anchor) : -1;
      if (range && start >= 0) {
        const end = repoOrder.indexOf(id);
        return { workspaceId: workspace.id, active: true, anchor: current?.anchor,
          ids: repoOrder.slice(Math.min(start, end), Math.max(start, end) + 1) };
      }
      const ids = repoOrder.filter((item) => current?.ids.includes(item));
      return { workspaceId: workspace.id, active: true, anchor: id, ids: !toggle ? [id]
        : ids.includes(id) ? ids.filter((item) => item !== id) : [...ids, id] };
    });
    setRepoMenu(null);
  };
  const finishRepoSelection = () => {
    setRepoSelection(undefined);
    selectionButton.current?.focus();
  };
  const selectAllRepositories = () => {
    if (!workspace || !repoOrder.length) return;
    setRepoMenu(null);
    setCollapsedWorkspace(undefined);
    setRepoSelection({ workspaceId: workspace.id, active: true, ids: repoOrder, anchor: selection?.anchor ?? repoOrder[0] });
  };
  const selectWorkspace = async (id: string) => {
    setRepoMenu(null);
    if (id === workspace?.id) {
      setCollapsedWorkspace((previous) => previous === id ? undefined : id);
      return;
    }
    setCollapsedWorkspace(undefined);
    setRepoSelection(undefined);
    clearTerminalSelection();
    closeOverlay();
    try {
      await update((previous) => previous.activeWorkspace === id ? previous : { ...previous, activeWorkspace: id });
      setMaximized(null);
    } catch { /* The workspace saver displays the error. */ }
  };
  const tabbed = config.layout === 'tabs';
  const gridLayout = config.layout === 'tall' ? 'tall' : 'wide';
  const layout = terminalRows(visible.length, width, gridLayout);
  const hideBrowser = () => {
    setOpenBrowsers((previous) => {
      const next = new Set(previous);
      next.delete(browserId);
      return next;
    });
    document.getElementById('workspace-browser-toggle')?.focus();
  };
  const browser = hasNativeTitlebarOverlay
    ? <WorkspaceBrowser key={browserId} id={browserId} open={browserOpen} onClose={hideBrowser} />
    : undefined;
  const browserInTab = tabbed && !!selected;
  const layoutText = layout.length > 1 && new Set(layout).size > 1 ? layout.join(' + ') : `${layout[0]} × ${layout.length}`;

  const folders = {
    busy: folderOperation,
    onOpenFolder: () => { void openFolder(true); },
    onClone: cloneRepository,
  };

  const leaveTerminalHeaders = (event: { target: EventTarget }) => {
    if (selectedTerminals.length && event.target instanceof Element && !event.target.closest('.session-header')) {
      clearTerminalSelection();
    }
  };

  return <div className={shellClass} data-sidebar-hidden={config.sidebarHidden} data-agent-open={agentOpen}
    data-android-open={!!androidSession} style={androidWidth ? { '--android-pane-width': androidWidth + 'px' } as CSSProperties : undefined}
    onPointerDownCapture={leaveTerminalHeaders} onFocusCapture={leaveTerminalHeaders}>
    <WorkspaceToolbar sidebarHidden={config.sidebarHidden} folders={folders}
      layout={config.layout} gridSize={maximized ? '1 × 1' : layoutText}
      browserOpen={browserOpen} onToggleBrowser={hasNativeTitlebarOverlay ? () => {
        if (browserOpen) hideBrowser();
        else openBrowserRequests([browserId]);
      } : undefined}
      hasHistory={config.workspaces.some((item) => item.repositories.length > 0)}
      shutdown={shutdown.status} shutdownPending={shutdown.pending} onToggleShutdown={() => { void shutdown.toggle(); }}
      onToggleSidebar={() => { void update((previous) => ({ ...previous, sidebarHidden: !previous.sidebarHidden })); }}
      onHistory={() => setOverlay({ type: 'history' })}
      onLayout={(layout) => {
        setMaximized(null);
        void update((previous) => ({ ...previous, layout }));
      }}
      onNewSession={selectedRepo ? () => {
        if (selected) void addSession(selectedRepo, selected.name, selected.cwd, 'codex');
        else openOverlay('new', selectedRepo);
      } : undefined}
      showAndroid={!!selected} androidOpen={!!androidSession} onToggleAndroid={androidSession || (selected && androidProjects) ? () => {
        if (androidSession) setAndroidTarget(undefined);
        else if (selected && androidProjects) {
          setAgentOpen(false);
          setAndroidTarget({ id: selected.id, cwd: selected.cwd, projects: androidProjects });
        }
      } : undefined}
      agentOpen={agentOpen} onToggleAgent={() => {
        setAgentOpen(!agentOpen);
        if (!agentOpen) {
          setAndroidTarget(undefined);
          setAgentFocus((value) => value + 1);
        }
      }}
      onSettings={() => setOverlay({ type: 'settings' })} />
    <aside className="sidebar" aria-label="Workspace sidebar" inert={config.sidebarHidden}
      onKeyDown={(event) => {
        if (event.key.toLowerCase() === 'a' && (event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && repoOrder.length) {
          event.preventDefault();
          if (!removingRepositories && !event.repeat) selectAllRepositories();
        }
      }}>
      <div className="sidebar-heading"><span>Workspaces</span><button className="icon-button" title="New workspace" aria-label="New workspace"
        onClick={() => setOverlay({ type: 'workspace' })}><Plus /></button></div>
      <div className="sidebar-tree">
        {config.workspaces.map((item) => <div className="workspace-group" key={item.id}>
          <button className={'workspace-row' + (item.id === workspace?.id ? ' current' : '')}
            aria-expanded={item.id === workspace?.id && item.id !== collapsedWorkspace}
            onClick={() => { void selectWorkspace(item.id); }}>
            <ChevronRight className="disclosure-chevron" /><FolderClosed /><span>{item.name}</span>
          </button>
          <Presence open={item.id === workspace?.id && item.id !== collapsedWorkspace} variant="fold">
            {item.repositories.map((repo) => <div className="repo-group" key={repo.id}>
              <div className="repo-row" data-selected={selectedRepos.includes(repo.id) || undefined}>
                <RepositoryRow repo={repo} selecting={selecting} selected={selectedRepos.includes(repo.id)}
                  onExpand={() => {
                    if (!selecting) {
                      setRepoSelection({ workspaceId: item.id, ids: [], anchor: repo.id, active: false });
                    }
                    void editRepo(repo.id, (value) => ({ ...value, expanded: !value.expanded }));
                  }}
                  onSelect={(range, toggle) => updateRepoSelection(repo.id, range, toggle)} />
                <button className="icon-button row-action" title={'New session in ' + repo.name} aria-label={'New session in ' + repo.name}
                  onClick={() => { void addSession(repo, repo.name, repo.path, 'codex'); }}><Plus /></button>
                <button className="icon-button row-action" title={repo.name + ' actions'} aria-label={repo.name + ' actions'}
                  aria-expanded={repoMenu === repo.id} onClick={() => {
                    setRepoMenu(repoMenu === repo.id ? null : repo.id);
                    if (repoMenu !== repo.id && !repo.plainFolder) void refreshTrees(repo);
                  }}><Ellipsis /></button>
              </div>
              <Presence open={repo.expanded} variant="fold"><div className="repo-children">
                {visible.filter((session) => session.repoId === repo.id).map((session) => {
                  const status = states[session.id]?.status ?? 'idle';
                  return <button className={'tree-row session-row' + (selected?.id === session.id ? ' current' : '')} key={session.id}
                    title={session.name + ' · ' + statusLabel[status]} onClick={() => focusTerminal(session.id)}>
                    <StatusDot state={status} /><span>{session.name}</span>
                  </button>;
                })}
                <button className="tree-row muted" onClick={() => openOverlay('history', repo)}><History /><span>Previous sessions</span></button>
              </div></Presence>
              <Presence open={repoMenu === repo.id} variant="fold"><div className="repo-children repo-tools" aria-label={repo.name + ' actions'}>
                {!repo.plainFolder && <Disclosure className="worktree-options" label="Worktrees">
                  {(trees[repo.id] ?? []).filter((tree) => tree.path !== repo.path && !tree.bare).map((tree) => <div className="repo-row" key={tree.path}>
                    <button className="tree-row worktree-row" title={tree.path + (tree.dirty ? ' · Uncommitted changes' : '')}
                      onClick={() => { setRepoMenu(null); void addSession(repo, tree.branch || fileName(tree.path), tree.path, 'codex'); }}><GitBranch /><span>{tree.branch || fileName(tree.path)}</span>
                      {tree.dirty && <span className="dirty-mark" aria-label="Uncommitted changes" />}
                    </button>
                    <button className="icon-button row-action" title="Remove worktree" aria-label={'Remove worktree ' + fileName(tree.path)}
                      disabled={!!tree.locked} onClick={() => { void removeWorktree(repo, tree); }}><Trash2 /></button>
                  </div>)}
                  <button className="tree-row" onClick={() => openOverlay('worktree', repo)}><GitFork /><span>New worktree</span></button>
                </Disclosure>}
                {!repo.plainFolder && selected?.repoId === repo.id && <button className="tree-row" onClick={() => {
                  setRepoMenu(null);
                  void refreshTrees(repo);
                  setOverlay({ type: 'move', repoId: repo.id, sessionId: selected.id });
                }}><GitBranch /><span>Change session checkout</span></button>}
                <button className="tree-row" onClick={() => openOverlay('new', repo)}><Plus /><span>Configure session</span></button>
                <button className="tree-row" onClick={() => openOverlay('repo', repo)}><Settings /><span>Repository settings</span></button>
                <button className="tree-row" onClick={() => updateRepoSelection(repo.id, false, true)}><ListChecks /><span>{selectedRepos.includes(repo.id) ? 'Deselect' : 'Select'}</span></button>
                <button className="tree-row" disabled={removingRepositories}
                  onClick={() => { void removeRepositories([repo.id]); }}><FolderMinus /><span>Remove from workspace</span></button>
              </div></Presence>
            </div>)}
          </Presence>
        </div>)}
      </div>
      {workspace && <footer className="sidebar-footer" data-selecting={selecting}>
        <div className="sidebar-footer-actions">
          {selecting
            ? <button className="text-button" aria-disabled={removingRepositories || selectedRepos.length === repoOrder.length}
              onClick={() => {
                if (!removingRepositories && selectedRepos.length < repoOrder.length) selectAllRepositories();
              }}>Select all</button>
            : <button className="text-button" disabled={folders.busy} onClick={() => { void openFolder(); }}><FolderPlus /> Add folder</button>}
          {!!repoOrder.length && <button ref={selectionButton} className="text-button" aria-keyshortcuts={selecting ? 'Escape' : undefined}
            title={selecting ? 'Clear selection (Esc)' : undefined} onClick={() => {
            if (selecting) finishRepoSelection();
            else {
              setRepoMenu(null);
              setCollapsedWorkspace(undefined);
              setRepoSelection({ workspaceId: workspace.id, active: true, ids: [] });
            }
          }}>{selecting ? 'Clear selection' : 'Select'}</button>}
        </div>
        <Presence open={selecting && !!selectedRepos.length} variant="fold">
          <div className="repository-batch-actions">
            <button type="button" disabled={removingRepositories} onClick={() => setCleanup({ workspaceId: workspace.id, ids: selectedRepos })}>
              <Trash2 /> {selectedRepos.length === repoOrder.length ? 'Clean all' : `Clean selected (${selectedRepos.length})`}
            </button>
            <button className="sidebar-remove" disabled={removingRepositories}
              onClick={async () => {
                if (await removeRepositories(selectedRepos)) {
                  setRepoSelection((previous) => previous === selection ? undefined : previous);
                }
              }}><FolderMinus /> {removingRepositories ? 'Removing…' : `Remove selected (${selectedRepos.length})`}</button>
          </div>
        </Presence>
      </footer>}
    </aside>
    <main className="workspace">
      {error && <div className="workspace-error" role="alert"><span>{error}</span><button className="icon-button" aria-label="Dismiss error" onClick={() => setError('')}><X /></button></div>}
      {cloneOutput && <CloneProgress key={cloneOutput.startedAt} output={cloneOutput} onDismiss={dismissCloneOutput} />}
      <div className="workspace-content">
        {browserInTab && <SessionTabs sessions={visible} states={states} active={selected.id} onSelect={focusSession} />}
        <div className="workspace-body browser-split" data-browser={!browserInTab && browserOpen || undefined}
          data-browser-only={browserOpen && !visible.length || undefined}>
          <div className="workspace-deck" ref={workspaceSurface} hidden={browserOpen && !visible.length}>
            <Presence open={!visible.length} variant="pane" className="workspace-home">
              <section className="workspace-empty" aria-label="Start in a folder">
                <div className="folder-launcher">
                  <FolderActions {...folders} />
                  {recent.length > 0 && <section className="recent-repositories" aria-labelledby="recent-repositories-heading">
                    <h2 id="recent-repositories-heading">Recent repositories</h2>
                    <ul>
                      {recent.map((repo) => <li key={repo.path}>
                        <button type="button" className="text-button" title={repo.path} disabled={folders.busy}
                          onClick={() => { void openFolder(true, repo.path); }}>
                          <FolderGit2 /><span>{repo.name}</span>
                        </button>
                      </li>)}
                    </ul>
                  </section>}
                </div>
              </section>
            </Presence>
            <div className="grid-wrap">
              <Grid layout={gridLayout} width={width} maximized={maximized} tabId={browserInTab ? selected.id : undefined}
                tabBrowser={browserInTab ? browser : undefined} browserOpen={browserOpen} split={config.split}
                sidebarHidden={config.sidebarHidden} hasError={!!error}
                onSplit={(key, value) => update((previous) => ({ ...previous, split: { ...previous.split, [key]: value } }))}
                items={groups.flat().flatMap((session) => {
                  const repo = config.workspaces.find((item) => item.id === session.workspaceId)?.repositories.find((item) => item.id === session.repoId);
                  if (!repo) return [];
                  const inView = session.workspaceId === workspace?.id;
                  const position = visibleOrder.get(session.id) ?? -1;
                  const earlier = position > 0 ? visible[position - 1]?.id : undefined;
                  const later = position >= 0 ? visible[position + 1]?.id : undefined;
                  return [{ id: session.id, group: repo.id, visible: inView, active: selected?.id === session.id, content: <SessionPanel session={session} repo={repo} request={launches[session.id]}
                    selected={selectedTerminals.includes(session)}
                    live={states[session.id]} preferences={config.preferences} requestedView={sessionViews[session.id]}
                    terminalFocus={terminalFocus?.id === session.id ? terminalFocus.request : undefined}
                    visible={inView && (tabbed ? selected?.id === session.id : !maximized || maximized === session.id)} maximized={!tabbed && maximized === session.id} composer={composing === session.id}
                    onMoveEarlier={earlier ? () => reorderSession(session.id, earlier) : undefined}
                    onMoveLater={later ? () => reorderSession(session.id, later) : undefined}
                    onMoveTo={(target) => reorderSession(session.id, target)}
                    onFocus={() => focusSession(session.id)}
                    onMaximize={tabbed ? undefined : () => setMaximized((value) => value === session.id ? null : session.id)}
                    onClose={() => { void closeSession(session); }}
                    onSwitchBranch={(branch, checkout, onProgress) => switchBranch(session, branch, checkout, onProgress)}
                    onLaunchSettled={(message) => finishLaunch(session.id, message)}
                    onLaunch={(mode, threadId) => { void launch(session, mode, threadId); }}
                    onComposer={() => toggleComposer(session.id)} /> }];
                })} />
            </div>
          </div>
          {!browserInTab && browser}
        </div>
      </div>
      {androidSession && <div ref={setAndroidToolsHost} className="android-tools-host" />}
    </main>
    {androidSession && androidTarget && <AndroidPreview key={androidSession.id + ':' + androidSession.cwd}
      id={androidSession.id} name={androidSession.name} projects={androidTarget.projects} toolsHost={androidToolsHost}
      onResize={(width) => setAndroidWidth(Math.max(254, Math.min(840, window.innerWidth * 0.56, width)))}
      onHide={() => {
        setAndroidTarget(undefined);
        document.getElementById('android-preview-toggle')?.focus();
      }} />}
    <AgentPanel open={agentOpen} focusRequest={agentFocus} preferences={config.preferences}
      request={launches[COMARCHY_AGENT_ID]} live={states[COMARCHY_AGENT_ID]}
      onHide={() => {
        setAgentOpen(false);
        document.getElementById('comarchy-agent-toggle')?.focus();
      }}
      onStart={() => { void launch({ id: COMARCHY_AGENT_ID }, 'codex'); }}
      onLaunchSettled={(message) => finishLaunch(COMARCHY_AGENT_ID, message)} />
    <Presence open={!!cleanup} variant="dialog">
      {cleanup && <CleanupDialog {...cleanup} onClose={() => setCleanup(undefined)} />}
    </Presence>
    <Presence open={!!overlay} variant="dialog">
      {overlay?.type === 'workspace' && <NameDialog title="New workspace" label="Name" onClose={closeOverlay} onSave={(name) => {
        const id = crypto.randomUUID();
        void update((previous) => ({ ...previous, activeWorkspace: id, workspaces: [...previous.workspaces, { id, name, repositories: [] }] }))
          .then(() => setMaximized(null), () => undefined);
        closeOverlay();
      }} />}
      {overlay?.type === 'settings' && <PreferencesDialog value={config.preferences} onClose={closeOverlay} onSave={(preferences) => {
        void update((previous) => ({ ...previous, preferences })); closeOverlay();
      }} />}
      {overlay?.type === 'repo' && overlayRepo && <RepositoryDialog repo={overlayRepo} onClose={closeOverlay}
        onSave={(settings) => { void editRepo(overlayRepo.id, (repo) => ({ ...repo, settings })); closeOverlay(); }} />}
      {overlay?.type === 'new' && overlayRepo && workspace && <NewSessionDialog repo={overlayRepo}
        repositories={workspace.repositories} worktrees={trees[overlayRepo.id] ?? []}
        cwd={overlayRepo.path} onSelectRepo={(repo) => openOverlay('new', repo)}
        onClose={closeOverlay} onSave={(name, path, mode) => { void addSession(overlayRepo, name, path, mode); }} />}
      {overlay?.type === 'move' && overlayRepo && moving && <MoveSessionDialog repo={overlayRepo} worktrees={trees[overlayRepo.id] ?? []}
        session={moving} onClose={closeOverlay} onSave={(path) => { void moveSession(moving, path); }} />}
      {overlay?.type === 'worktree' && overlayRepo && <WorktreeDialog repo={overlayRepo} onClose={closeOverlay} onCreated={(path) => {
        closeOverlay();
        void refreshTrees(overlayRepo);
        void addSession(overlayRepo, fileName(path), path, 'codex');
      }} />}
      {overlay?.type === 'history' && <HistoryDialog workspaces={config.workspaces} sessions={config.sessions}
        initialRepoId={overlay.repoId} onClose={closeOverlay}
        onNew={(repo, workspaceId) => { void addSession(repo, repo.name, repo.path, 'codex', null, false, undefined, workspaceId); }}
        onOpen={(repo, workspaceId, thread, fork) => {
          const name = (thread.name || thread.preview || fileName(thread.cwd)).split('\n')[0]!.slice(0, 80);
          void addSession(repo, name, thread.cwd, 'codex', thread.id, fork, undefined, workspaceId);
        }} />}
    </Presence>
  </div>;
}
