import { useState } from 'react';
import { ChevronDown, ChevronRight, Ellipsis, FolderClosed, FolderGit2, FolderPlus, GitBranch, GitFork, History, LayoutGrid, PanelLeft, Plus, Settings, SquareTerminal, Trash2, X } from 'lucide-react';
import { Grid, terminalRows } from '../../components/workspace/SessionGrid';
import { SessionPanel, StatusDot } from '../../components/session/SessionPanel';
import { HistoryDialog, MoveSessionDialog, NameDialog, NewSessionDialog, PreferencesDialog, RepositoryDialog, WorktreeDialog } from '../../components/session/Dialogs';
import type { HistoryThread } from '../../shared/types/workspace';
import { statusLabel } from '../../shared/utils/workspace';
import { fileName } from '../../shared/utils/files';
import { useWorkspace } from '../../hooks/useWorkspace';

export function WorkspaceScreen() {
  const { config, focusSession, focusTerminal, setMaximized, maximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, selected, selectedRepo, update, refreshTrees, openOverlay, addRepository, editRepo, launch, addSession, closeSession, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, finishLaunch, reorderSession } = useWorkspace();
  const [layoutMenu, setLayoutMenu] = useState(false);
  if (!config) return <main className="load-screen">{error || 'Opening workspace…'}</main>;
  const visibleOrder = new Map(visible.map((session, index) => [session.id, index]));
  const overlayRepo = overlay && 'repoId' in overlay ? workspace?.repositories.find((repo) => repo.id === overlay.repoId) : undefined;
  const moving = overlay?.type === 'move' ? visible.find((session) => session.id === overlay.sessionId) : undefined;
  const closeOverlay = () => setOverlay(undefined);
  const layout = terminalRows(visible.length, width, config.layout);
  const layoutText = layout.length > 1 && new Set(layout).size > 1 ? layout.join(' + ') : `${layout[0]} × ${layout.length}`;

  return <div className="app-shell" onPointerDown={(event) => {
    if (event.target instanceof Element && !event.target.closest('.layout-picker')) setLayoutMenu(false);
  }}>
    {!config.sidebarHidden && <aside className="sidebar" aria-label="Workspace sidebar">
      <div className="sidebar-heading"><span>Workspaces</span><button className="icon-button" title="New workspace" aria-label="New workspace"
        onClick={() => setOverlay({ type: 'workspace' })}><Plus /></button></div>
      <div className="sidebar-tree">
        {config.workspaces.map((item) => <div className="workspace-group" key={item.id}>
          <button className={'workspace-row' + (item.id === workspace?.id ? ' current' : '')}
            aria-expanded={item.id === workspace?.id}
            onClick={() => {
              setMaximized(null);
              void update((previous) => ({ ...previous, activeWorkspace: item.id }));
            }}>
            {item.id === workspace?.id ? <ChevronDown /> : <ChevronRight />}<FolderClosed /><span>{item.name}</span>
          </button>
          {item.id === workspace?.id && item.repositories.map((repo) => <div className="repo-group" key={repo.id}>
            <div className="repo-row">
              <button className="tree-row repo-toggle" aria-expanded={repo.expanded} title={repo.path} onClick={() => {
                void editRepo(repo.id, (value) => ({ ...value, expanded: !repo.expanded }));
                if (!repo.expanded) void refreshTrees(repo);
              }}>{repo.expanded ? <ChevronDown /> : <ChevronRight />}<FolderGit2 /><span>{repo.name}</span></button>
              <button className="icon-button row-action" title={'New session in ' + repo.name} aria-label={'New session in ' + repo.name}
                onClick={() => openOverlay('new', repo)}><Plus /></button>
              <button className="icon-button row-action" title={repo.name + ' actions'} aria-label={repo.name + ' actions'}
                aria-expanded={repoMenu === repo.id} onClick={() => setRepoMenu((value) => value === repo.id ? null : repo.id)}><Ellipsis /></button>
            </div>
            {repo.expanded && <div className="repo-children">
              {visible.filter((session) => session.repoId === repo.id).map((session) => {
                const status = states[session.id]?.status ?? 'idle';
                return <button className={'tree-row session-row' + (selected?.id === session.id ? ' current' : '')} key={session.id}
                  title={session.name + ' · ' + statusLabel[status]} onClick={() => focusTerminal(session.id)}>
                  <StatusDot state={status} /><span>{session.name}</span>
                </button>;
              })}
              {(trees[repo.id] ?? []).filter((tree) => tree.path !== repo.path && !tree.bare).map((tree) => <div className="repo-row" key={tree.path}>
                <button className="tree-row worktree-row" title={tree.path + (tree.dirty ? ' · Uncommitted changes' : '')}
                  onClick={() => openOverlay('new', repo, tree.path)}><GitBranch /><span>{tree.branch || fileName(tree.path)}</span>
                  {tree.dirty && <span className="dirty-mark" aria-label="Uncommitted changes" />}
                </button>
                <button className="icon-button row-action" title="Remove worktree" aria-label={'Remove worktree ' + fileName(tree.path)}
                  disabled={!!tree.locked} onClick={() => { void removeWorktree(repo, tree); }}><Trash2 /></button>
              </div>)}
              <button className="tree-row muted" onClick={() => openOverlay('history', repo)}><History /><span>Previous sessions</span></button>
            </div>}
            {repoMenu === repo.id && <div className="repo-children repo-tools" aria-label={repo.name + ' actions'}>
              <button className="tree-row" onClick={() => openOverlay('worktree', repo)}><GitFork /><span>New worktree</span></button>
              {selected?.repoId === repo.id && <button className="tree-row" onClick={() => {
                setRepoMenu(null);
                void refreshTrees(repo);
                setOverlay({ type: 'move', repoId: repo.id, sessionId: selected.id });
              }}><GitBranch /><span>Change session checkout</span></button>}
              <button className="tree-row" onClick={() => openOverlay('repo', repo)}><Settings /><span>Repository settings</span></button>
            </div>}
          </div>)}
        </div>)}
      </div>
      <footer className="sidebar-footer">
        <button className="text-button" onClick={() => { void addRepository(); }}><FolderPlus /> Add repository</button>
        <button className="icon-button" title="Settings" aria-label="Settings" onClick={() => setOverlay({ type: 'settings' })}><Settings /></button>
      </footer>
    </aside>}
    <main className="workspace" ref={workspaceSurface}>
      <div className="workspace-toolbar">
        <div className="toolbar-start"><button className="icon-button" aria-label={config.sidebarHidden ? 'Show sidebar' : 'Hide sidebar'}
          title={config.sidebarHidden ? 'Show sidebar' : 'Hide sidebar'}
          onClick={() => { void update((previous) => ({ ...previous, sidebarHidden: !previous.sidebarHidden })); }}><PanelLeft /></button>
          <span className="toolbar-divider" />
          <span className="workspace-title">{workspace?.name}</span>
        </div>
        <div className="toolbar-end">
          <div className="layout-picker" onBlur={(event) => {
            if (!event.currentTarget.contains(event.relatedTarget)) setLayoutMenu(false);
          }} onKeyDown={(event) => {
            if (event.key === 'Escape' && layoutMenu) {
              event.preventDefault();
              event.currentTarget.querySelector('button')?.focus();
              setLayoutMenu(false);
            }
          }}>
            <button className="layout-select text-button" aria-label="Terminal layout" aria-expanded={layoutMenu}
              title="Terminal layout" onClick={() => setLayoutMenu((open) => !open)}>
              <LayoutGrid /><span>{maximized ? '1 × 1' : layoutText}</span><ChevronDown />
            </button>
            {layoutMenu && <div className="layout-options" role="group" aria-label="Layout presets">
              {(['wide', 'tall'] as const).map((layout) => <button key={layout} aria-pressed={config.layout === layout}
                onMouseDown={(event) => event.preventDefault()} onClick={(event) => {
                  const trigger = event.currentTarget.closest('.layout-picker')?.querySelector('button');
                  trigger?.focus();
                  setMaximized(null);
                  setLayoutMenu(false);
                  void update((previous) => ({ ...previous, layout }));
                }}>{layout === 'wide' ? '3 × 2 · Wide' : '2 × 3 · Tall'}</button>)}
            </div>}
          </div>
          <button className="text-button new-session" title="New session" onClick={() => {
            if (selectedRepo) openOverlay('new', selectedRepo);
            else void addRepository();
          }}><Plus /> New session</button>
        </div>
      </div>
      {error && <div className="workspace-error" role="alert"><span>{error}</span><button className="icon-button" aria-label="Dismiss error" onClick={() => setError('')}><X /></button></div>}
      {!visible.length && <section className="workspace-empty">
        <div><SquareTerminal aria-hidden="true" /><strong>No sessions</strong>
          <button className="primary" onClick={() => {
            if (selectedRepo) openOverlay('new', selectedRepo);
            else void addRepository();
          }}>{selectedRepo ? <Plus /> : <FolderPlus />}{selectedRepo ? 'New session' : 'Add repository'}</button></div>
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
      void update((previous) => ({ ...previous, activeWorkspace: id, workspaces: [...previous.workspaces, { id, name, repositories: [] }] }));
      setMaximized(null);
      closeOverlay();
    }} />}
    {overlay?.type === 'settings' && <PreferencesDialog value={config.preferences} onClose={closeOverlay} onSave={(preferences) => {
      void update((previous) => ({ ...previous, preferences })); closeOverlay();
    }} />}
    {overlay?.type === 'repo' && overlayRepo && <RepositoryDialog repo={overlayRepo} onClose={closeOverlay}
      onSave={(settings) => { void editRepo(overlayRepo.id, (repo) => ({ ...repo, settings })); closeOverlay(); }} />}
    {overlay?.type === 'new' && overlayRepo && workspace && <NewSessionDialog repo={overlayRepo}
      repositories={workspace.repositories} worktrees={trees[overlayRepo.id] ?? []}
      cwd={overlay.cwd ?? overlayRepo.path} onSelectRepo={(repo) => openOverlay('new', repo)}
      onClose={closeOverlay} onSave={(name, path, mode) => { void addSession(overlayRepo, name, path, mode); }} />}
    {overlay?.type === 'move' && overlayRepo && moving && <MoveSessionDialog repo={overlayRepo} worktrees={trees[overlayRepo.id] ?? []}
      session={moving} onClose={closeOverlay} onSave={(path) => { void moveSession(moving, path); }} />}
    {overlay?.type === 'worktree' && overlayRepo && <WorktreeDialog repo={overlayRepo} onClose={closeOverlay} onCreated={(path) => {
      void refreshTrees(overlayRepo).then((list) => openOverlay('new', overlayRepo, list.find((tree) => tree.path === path)?.path ?? path));
    }} />}
    {overlay?.type === 'history' && overlayRepo && <HistoryDialog repo={overlayRepo}
      cwds={[...new Set([overlayRepo.path, ...overlayRepo.historyPaths, ...(trees[overlayRepo.id] ?? []).map((tree) => tree.path),
        ...config.sessions.filter((session) => session.repoId === overlayRepo.id).map((session) => session.cwd)])]}
      onClose={closeOverlay} onNew={() => openOverlay('new', overlayRepo)}
      onOpen={(thread: HistoryThread, fork) => { void addSession(overlayRepo,
        (thread.name || thread.preview || fileName(thread.cwd)).split('\n')[0]!.slice(0, 80), thread.cwd, 'codex', thread.id, fork); }} />}
  </div>;
}
