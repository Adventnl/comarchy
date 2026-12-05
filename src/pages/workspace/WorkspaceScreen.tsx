import { ChevronDown, ChevronRight, Ellipsis, FolderClosed, FolderGit2, FolderPlus, GitBranch, GitFork, History, Plus, Settings, Trash2, X } from 'lucide-react';
import { Grid, terminalRows } from '../../components/workspace/SessionGrid';
import { FolderActions } from '../../components/workspace/FolderActions';
import { hasNativeTitlebarOverlay, WorkspaceToolbar } from '../../components/workspace/WorkspaceToolbar';
import { SessionPanel, StatusDot } from '../../components/session/SessionPanel';
import { HistoryDialog, MoveSessionDialog, NameDialog, NewSessionDialog, PreferencesDialog, RepositoryDialog, WorktreeDialog } from '../../components/session/Dialogs';
import type { HistoryThread } from '../../shared/types/workspace';
import { statusLabel } from '../../shared/utils/workspace';
import { fileName } from '../../shared/utils/files';
import { useWorkspace } from '../../hooks/useWorkspace';
import { useShutdown } from '../../hooks/useShutdown';

export function WorkspaceScreen() {
  const { config, folderOperation, cloneRepository, focusSession, focusTerminal, setMaximized, maximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, recent, selected, selectedRepo, update, refreshTrees, openOverlay, openFolder, editRepo, launch, addSession, closeSession, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, finishLaunch, reorderSession } = useWorkspace();
  const shutdown = useShutdown(hasNativeTitlebarOverlay, setError);
  const shellClass = 'app-shell' + (hasNativeTitlebarOverlay ? ' native-titlebar-overlay' : '');
  if (!config) return <div className={shellClass}>
    <header className="window-toolbar" data-tauri-drag-region="true" />
    <main className="load-screen">{error || 'Opening workspace…'}</main>
  </div>;
  const visibleOrder = new Map(visible.map((session, index) => [session.id, index]));
  const overlayRepo = overlay && 'repoId' in overlay ? workspace?.repositories.find((repo) => repo.id === overlay.repoId) : undefined;
  const moving = overlay?.type === 'move' ? visible.find((session) => session.id === overlay.sessionId) : undefined;
  const closeOverlay = () => setOverlay(undefined);
  const selectWorkspace = async (id: string) => {
    setRepoMenu(null);
    closeOverlay();
    try {
      await update((previous) => previous.activeWorkspace === id ? previous : { ...previous, activeWorkspace: id });
      setMaximized(null);
    } catch { /* The workspace saver displays the error. */ }
  };
  const layout = terminalRows(visible.length, width, config.layout);
  const layoutText = layout.length > 1 && new Set(layout).size > 1 ? layout.join(' + ') : `${layout[0]} × ${layout.length}`;

  const folders = {
    busy: !!folderOperation,
    cloning: folderOperation === 'cloning',
    onOpenFolder: () => { void openFolder(true); },
    onClone: cloneRepository,
  };

  return <div className={shellClass}>
    <WorkspaceToolbar sidebarHidden={config.sidebarHidden} folders={folders}
      layout={config.layout} gridSize={visible.length ? (maximized ? '1 × 1' : layoutText) : undefined}
      historyRepo={selectedRepo}
      shutdown={shutdown.status} shutdownPending={shutdown.pending} onToggleShutdown={() => { void shutdown.toggle(); }}
      onToggleSidebar={() => { void update((previous) => ({ ...previous, sidebarHidden: !previous.sidebarHidden })); }}
      onHistory={() => { if (selectedRepo) openOverlay('history', selectedRepo); }}
      onLayout={(layout) => {
        setMaximized(null);
        void update((previous) => ({ ...previous, layout }));
      }}
      onNewSession={selectedRepo ? () => {
        if (selected) void addSession(selectedRepo, selected.name, selected.cwd, 'codex');
        else openOverlay('new', selectedRepo);
      } : undefined}
      onSettings={() => setOverlay({ type: 'settings' })} />
    {!config.sidebarHidden && <aside className="sidebar" aria-label="Workspace sidebar">
      <div className="sidebar-heading"><span>Workspaces</span><button className="icon-button" title="New workspace" aria-label="New workspace"
        onClick={() => setOverlay({ type: 'workspace' })}><Plus /></button></div>
      <div className="sidebar-tree">
        {config.workspaces.map((item) => <div className="workspace-group" key={item.id}>
          <button className={'workspace-row' + (item.id === workspace?.id ? ' current' : '')}
            aria-expanded={item.id === workspace?.id}
            onClick={() => { void selectWorkspace(item.id); }}>
            {item.id === workspace?.id ? <ChevronDown /> : <ChevronRight />}<FolderClosed /><span>{item.name}</span>
          </button>
          {item.id === workspace?.id && item.repositories.map((repo) => <div className="repo-group" key={repo.id}>
            <div className="repo-row">
              <button className="tree-row repo-toggle" aria-expanded={repo.expanded} title={repo.path} onClick={() => {
                void editRepo(repo.id, (value) => ({ ...value, expanded: !repo.expanded }));
              }}>{repo.expanded ? <ChevronDown /> : <ChevronRight />}{repo.plainFolder ? <FolderClosed /> : <FolderGit2 />}<span>{repo.name}</span></button>
              <button className="icon-button row-action" title={'New session in ' + repo.name} aria-label={'New session in ' + repo.name}
                onClick={() => { void addSession(repo, repo.name, repo.path, 'codex'); }}><Plus /></button>
              <button className="icon-button row-action" title={repo.name + ' actions'} aria-label={repo.name + ' actions'}
                aria-expanded={repoMenu === repo.id} onClick={() => {
                  setRepoMenu(repoMenu === repo.id ? null : repo.id);
                  if (repoMenu !== repo.id && !repo.plainFolder) void refreshTrees(repo);
                }}><Ellipsis /></button>
            </div>
            {repo.expanded && <div className="repo-children">
              {visible.filter((session) => session.repoId === repo.id).map((session) => {
                const status = states[session.id]?.status ?? 'idle';
                return <button className={'tree-row session-row' + (selected?.id === session.id ? ' current' : '')} key={session.id}
                  title={session.name + ' · ' + statusLabel[status]} onClick={() => focusTerminal(session.id)}>
                  <StatusDot state={status} /><span>{session.name}</span>
                </button>;
              })}
              <button className="tree-row muted" onClick={() => openOverlay('history', repo)}><History /><span>Previous sessions</span></button>
            </div>}
            {repoMenu === repo.id && <div className="repo-children repo-tools" aria-label={repo.name + ' actions'}>
              {!repo.plainFolder && <details className="worktree-options">
                <summary>Worktrees</summary>
                {(trees[repo.id] ?? []).filter((tree) => tree.path !== repo.path && !tree.bare).map((tree) => <div className="repo-row" key={tree.path}>
                  <button className="tree-row worktree-row" title={tree.path + (tree.dirty ? ' · Uncommitted changes' : '')}
                    onClick={() => { setRepoMenu(null); void addSession(repo, tree.branch || fileName(tree.path), tree.path, 'codex'); }}><GitBranch /><span>{tree.branch || fileName(tree.path)}</span>
                    {tree.dirty && <span className="dirty-mark" aria-label="Uncommitted changes" />}
                  </button>
                  <button className="icon-button row-action" title="Remove worktree" aria-label={'Remove worktree ' + fileName(tree.path)}
                    disabled={!!tree.locked} onClick={() => { void removeWorktree(repo, tree); }}><Trash2 /></button>
                </div>)}
                <button className="tree-row" onClick={() => openOverlay('worktree', repo)}><GitFork /><span>New worktree</span></button>
              </details>}
              {!repo.plainFolder && selected?.repoId === repo.id && <button className="tree-row" onClick={() => {
                setRepoMenu(null);
                void refreshTrees(repo);
                setOverlay({ type: 'move', repoId: repo.id, sessionId: selected.id });
              }}><GitBranch /><span>Change session checkout</span></button>}
              <button className="tree-row" onClick={() => openOverlay('new', repo)}><Plus /><span>Configure session</span></button>
              <button className="tree-row" onClick={() => openOverlay('repo', repo)}><Settings /><span>Repository settings</span></button>
            </div>}
          </div>)}
        </div>)}
      </div>
      <footer className="sidebar-footer">
        {workspace && <button className="text-button" disabled={folders.busy} onClick={() => { void openFolder(); }}><FolderPlus /> Add folder</button>}
      </footer>
    </aside>}
    <main className="workspace" ref={workspaceSurface}>
      {error && <div className="workspace-error" role="alert"><span>{error}</span><button className="icon-button" aria-label="Dismiss error" onClick={() => setError('')}><X /></button></div>}
      {!visible.length && <section className="workspace-empty" aria-label="Start in a folder">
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
      </section>}
      <div className={'grid-wrap' + (!visible.length ? ' no-visible-panels' : '')}>
        <Grid layout={config.layout} width={width} maximized={maximized} split={config.split}
          onSplit={(key, value) => { void update((previous) => ({ ...previous, split: { ...previous.split, [key]: value } })); }}
          onReorder={reorderSession}
          items={groups.flat().flatMap((session) => {
            const repo = config.workspaces.find((item) => item.id === session.workspaceId)?.repositories.find((item) => item.id === session.repoId);
            if (!repo) return [];
            const inView = session.workspaceId === workspace?.id;
            const position = visibleOrder.get(session.id) ?? -1;
            const earlier = position > 0 ? visible[position - 1]?.id : undefined;
            const later = position >= 0 ? visible[position + 1]?.id : undefined;
            return [{ id: session.id, group: repo.id, visible: inView, content: <SessionPanel session={session} repo={repo} request={launches[session.id]}
              live={states[session.id]} preferences={config.preferences} active={selected?.id === session.id}
              terminalFocus={terminalFocus?.id === session.id ? terminalFocus.request : undefined}
              visible={inView && (!maximized || maximized === session.id)} maximized={maximized === session.id} composer={composing === session.id}
              onMoveEarlier={earlier ? () => reorderSession(session.id, earlier) : undefined}
              onMoveLater={later ? () => reorderSession(session.id, later) : undefined}
              onFocus={() => focusSession(session.id)}
              onMaximize={() => setMaximized((value) => value === session.id ? null : session.id)}
              onClose={() => { void closeSession(session); }}
              onSwitchBranch={(branch, checkout) => switchBranch(session, branch, checkout)}
              onLaunchSettled={(message) => finishLaunch(session.id, message)}
              onLaunch={(mode, threadId) => { void launch(session, mode, threadId); }}
              onComposer={() => toggleComposer(session.id)} /> }];
          })} />
      </div>
    </main>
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
    {overlay?.type === 'history' && overlayRepo && <HistoryDialog repo={overlayRepo}
      cwds={[...new Set([overlayRepo.path, ...overlayRepo.historyPaths, ...(trees[overlayRepo.id] ?? []).map((tree) => tree.path),
        ...config.sessions.filter((session) => session.repoId === overlayRepo.id).map((session) => session.cwd)])]}
      onClose={closeOverlay} onNew={() => { void addSession(overlayRepo, overlayRepo.name, overlayRepo.path, 'codex'); }}
      onOpen={(thread: HistoryThread, fork) => { void addSession(overlayRepo,
        (thread.name || thread.preview || fileName(thread.cwd)).split('\n')[0]!.slice(0, 80), thread.cwd, 'codex', thread.id, fork); }} />}
  </div>;
}
