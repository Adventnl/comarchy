import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ask, open } from '@tauri-apps/plugin-dialog';
import { ChevronDown, ChevronRight, Ellipsis, FolderClosed, FolderGit2, FolderPlus, GitBranch, GitFork, History, LayoutGrid, PanelLeft, Plus, Settings, SquareTerminal, Trash2, X } from 'lucide-react';
import { Grid, terminalRows } from './Grid';
import { SessionPanel, StatusDot } from './SessionPanel';
import { HistoryDialog, MoveSessionDialog, NameDialog, NewSessionDialog, PreferencesDialog, RepositoryDialog, WorktreeDialog } from './Dialogs';
import type { Config, HistoryThread, LaunchMode, LaunchRequest, LiveState, Repository, Session, Worktree } from './model';
import { blankSettings, fileName, statusLabel } from './model';

type Overlay =
  | { type: 'workspace' | 'settings' }
  | { type: 'repo' | 'history' | 'worktree' | 'new'; repoId: string; cwd?: string }
  | { type: 'move'; repoId: string; sessionId: string };

function groupSessions(sessions: Session[]) {
  const groups = new Map<string, Session[]>();
  for (const session of sessions) {
    const key = JSON.stringify([session.workspaceId, session.repoId]);
    const group = groups.get(key) ?? [];
    if (!groups.has(key)) groups.set(key, group);
    group.push(session);
  }
  return [...groups.values()];
}

export function App() {
  const [config, setConfig] = useState<Config>();
  const current = useRef<Config | undefined>(undefined);
  const saves = useRef(Promise.resolve());
  const starting = useRef(new Set<string>());
  const [focus, setFocus] = useState<string | null>(null);
  const [terminalFocus, setTerminalFocus] = useState<{ id: string; request: number }>();
  const [maximized, setMaximized] = useState<string | null>(null);
  const [composing, setComposing] = useState<string | null>(null);
  const [launches, setLaunches] = useState<Record<string, LaunchRequest>>({});
  const [states, setStates] = useState<Record<string, LiveState>>({});
  const [trees, setTrees] = useState<Record<string, Worktree[]>>({});
  const [overlay, setOverlay] = useState<Overlay>();
  const [repoMenu, setRepoMenu] = useState<string | null>(null);
  const [layoutMenu, setLayoutMenu] = useState(false);
  const [error, setError] = useState('');
  const [width, setWidth] = useState(1200);
  const workspaceSurface = useRef<HTMLElement>(null);
  const workspace = config?.workspaces.find((item) => item.id === config.activeWorkspace);
  const groups = groupSessions(config?.sessions ?? []);
  const visible = groups.flat().filter((session) => session.workspaceId === workspace?.id);
  const selected = visible.find((session) => session.id === focus) ?? visible[0];
  const selectedRepo = workspace?.repositories.find((repo) => repo.id === selected?.repoId) ?? workspace?.repositories[0];

  function update(edit: (previous: Config) => Config) {
    if (!current.current) return Promise.resolve();
    const next = edit(current.current);
    current.current = next;
    setConfig(next);
    const task = saves.current.catch(() => {}).then(() => invoke<void>('workspace_save', { config: next }));
    saves.current = task;
    void task.catch((reason) => setError(String(reason)));
    return task;
  }

  function focusSession(id: string) {
    const session = current.current?.sessions.find((item) => item.id === id);
    if (!session) return;
    if (session.workspaceId !== current.current?.activeWorkspace) {
      void update((previous) => ({ ...previous, activeWorkspace: session.workspaceId }));
    }
    setFocus(id);
    setMaximized((previous) => previous && previous !== id ? null : previous);
  }

  function focusTerminal(id: string) {
    focusSession(id);
    setTerminalFocus((previous) => ({ id, request: (previous?.request ?? 0) + 1 }));
  }

  useEffect(() => {
    let disposed = false;
    void invoke<Config>('workspace_load').then((loaded) => {
      if (disposed) return;
      current.current = loaded;
      setConfig(loaded);
    }).catch((reason) => setError(String(reason)));

    const listeners = [
      listen<{ id: string; state: LiveState; running: boolean }>('session-state', ({ payload }) => {
        const { id, state, running } = payload;
        setStates((previous) => ({ ...previous, [id]: { ...state, running } }));
        if (state.threadId && current.current) {
          const next = { ...current.current, sessions: current.current.sessions.map((item) =>
            item.id === id ? { ...item, threadId: state.threadId } : item) };
          current.current = next;
          setConfig(next);
        }
      }),
      listen<string>('focus-session', ({ payload }) => focusTerminal(payload)),
      listen<string>('workspace-error', ({ payload }) => setError(payload)),
    ];
    return () => { disposed = true; listeners.forEach((listener) => { void listener.then((off) => off()); }); };
  }, []);

  useEffect(() => {
    const surface = workspaceSurface.current;
    if (!surface) return;
    const observer = new ResizeObserver(([entry]) => { if (entry) setWidth(entry.contentRect.width); });
    observer.observe(surface);
    return () => observer.disconnect();
  }, [!!config]);

  function refreshTrees(repo: Repository) {
    return invoke<Worktree[]>('checkout_worktrees', { cwd: repo.path, includeDirty: true })
      .then((list) => { setTrees((old) => ({ ...old, [repo.id]: list })); return list; })
      .catch((reason) => { setError(String(reason)); return []; });
  }

  useEffect(() => {
    for (const repo of workspace?.repositories ?? []) if (repo.expanded) void refreshTrees(repo);
  }, [workspace?.id]);

  function openOverlay(type: 'new' | 'repo' | 'history' | 'worktree', repo: Repository, cwd?: string) {
    setRepoMenu(null);
    if (type === 'history' || type === 'new') void refreshTrees(repo);
    setOverlay({ type, repoId: repo.id, cwd });
  }

  async function addRepository() {
    if (!workspace) return;
    try {
      const chosen = await open({ directory: true, title: 'Add local repository' });
      if (typeof chosen !== 'string') return;
      const path = await invoke<string>('repository_root', { path: chosen });
      if (workspace.repositories.some((repo) => repo.path === path)) {
        setError('This repository is already in the workspace.');
        return;
      }
      const repo = { id: crypto.randomUUID(), path, name: fileName(path), expanded: true, historyPaths: [], settings: blankSettings };
      await update((previous) => ({ ...previous, workspaces: previous.workspaces.map((item) =>
        item.id === workspace.id ? { ...item, repositories: [...item.repositories, repo] } : item) }));
      openOverlay('new', repo);
    } catch (reason) { setError(String(reason)); }
  }

  function editRepo(id: string, edit: (repo: Repository) => Repository) {
    return update((previous) => ({
      ...previous,
      workspaces: previous.workspaces.map((item) => item.id === workspace?.id
        ? { ...item, repositories: item.repositories.map((repo) => repo.id === id ? edit(repo) : repo) }
        : item),
    }));
  }

  async function launch(session: Session, mode: LaunchMode, threadId: string | null = null, fork = false) {
    if (starting.current.has(session.id)) return;
    starting.current.add(session.id);
    try {
      let cwd = session.cwd;
      let repo: Repository | undefined;
      if (mode === 'codex') {
        repo = current.current?.workspaces.find((item) => item.id === session.workspaceId)
          ?.repositories.find((item) => item.id === session.repoId);
        if (!repo) throw new Error('Repository no longer exists.');
        cwd = await invoke<string>('prepare_agent_checkout', { repository: repo.path, cwd, name: session.name });
      }
      if (launches[session.id]) await invoke('stop_terminal', { id: session.id });
      if (cwd !== session.cwd) {
        await changeCheckout(session, cwd, session.threadId);
        if (repo) void refreshTrees(repo);
      }
      setStates((previous) => ({ ...previous, [session.id]: { status: 'idle', threadId: null, turnId: null, message: null, canCompose: false } }));
      setLaunches((previous) => ({ ...previous, [session.id]: { mode, threadId, fork, key: crypto.randomUUID() } }));
      focusTerminal(session.id);
    } catch (reason) { setError(String(reason)); }
    finally { starting.current.delete(session.id); }
  }

  async function addSession(repo: Repository, name: string, cwd: string, mode: LaunchMode, threadId: string | null = null, fork = false, after?: string) {
    if (!workspace) return;
    if (threadId && !fork) {
      const existing = current.current?.sessions.find((session) => session.threadId === threadId);
      if (existing) {
        focusSession(existing.id);
        const running = launches[existing.id] && states[existing.id]?.running !== false
          && states[existing.id]?.status !== 'disconnected';
        if (!running || (launches[existing.id]?.mode !== 'codex'
          && await ask('Stop this terminal and resume the Codex conversation?', { title: existing.name, kind: 'warning' }))) {
          void launch(existing, 'codex', threadId);
        }
        setOverlay(undefined);
        return;
      }
    }
    if ((current.current?.sessions.filter((session) => session.workspaceId === workspace.id).length ?? 0) >= 6) {
      setError('Close a session to make room in this workspace.');
      return;
    }
    const session: Session = { id: crypto.randomUUID(), repoId: repo.id, workspaceId: workspace.id, name, cwd, threadId: fork ? null : threadId };
    setOverlay(undefined);
    setMaximized(null);
    try {
      await update((previous) => {
        const sessions = groupsForInsert(previous.sessions, session, after);
        return {
          ...previous, sessions,
          workspaces: previous.workspaces.map((item) => item.id === workspace.id
            ? { ...item, repositories: item.repositories.map((itemRepo) => itemRepo.id === repo.id
              ? { ...itemRepo, expanded: true, historyPaths: [...new Set([...itemRepo.historyPaths, cwd])] } : itemRepo) }
            : item),
        };
      });
      await launch(session, mode, threadId, fork);
    } catch (reason) { setError(String(reason)); }
  }

  function groupsForInsert(sessions: Session[], session: Session, after?: string) {
    const grouped = groupSessions(sessions);
    const group = grouped.find(([item]) => item?.repoId === session.repoId && item.workspaceId === session.workspaceId);
    if (!group) return [...grouped.flat(), session];
    const index = after ? group.findIndex((item) => item.id === after) : -1;
    group.splice(index < 0 ? group.length : index + 1, 0, session);
    return grouped.flat();
  }

  async function closeSession(session: Session) {
    if (starting.current.has(session.id)) {
      setError('Wait for the terminal to finish opening.');
      return;
    }
    try {
      if (launches[session.id] && states[session.id]?.running !== false
        && !await ask('Close this terminal and stop its process?', { title: session.name, kind: 'warning' })) return;
      await invoke('stop_terminal', { id: session.id });
      await update((previous) => ({ ...previous, sessions: previous.sessions.filter((item) => item.id !== session.id) }));
      setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      if (maximized === session.id) setMaximized(null);
      if (composing === session.id) setComposing(null);
    } catch (reason) { setError(String(reason)); }
  }

  async function removeWorktree(repo: Repository, tree: Worktree) {
    try {
      if (current.current?.sessions.some((session) => session.cwd === tree.path)) {
        setError('Close the sessions assigned to this worktree first.');
        return;
      }
      const description = tree.dirty ? 'This worktree contains uncommitted or ignored files. Remove it and discard those files?' : 'Remove this worktree?';
      if (!await ask(description, { title: fileName(tree.path), kind: 'warning' })) return;
      await invoke('checkout_worktree_remove', { cwd: repo.path, path: tree.path, confirmed: true, force: tree.dirty === true });
      await editRepo(repo.id, (currentRepo) => ({ ...currentRepo, historyPaths: [...new Set([...currentRepo.historyPaths, tree.path])] }));
      await refreshTrees(repo);
    } catch (reason) { setError(String(reason)); }
  }

  function changeCheckout(session: Session, cwd: string, threadId: string | null = null) {
    return update((previous) => ({ ...previous, sessions: previous.sessions.map((item) =>
      item.id === session.id ? { ...item, cwd, threadId } : item),
      workspaces: previous.workspaces.map((item) => item.id === session.workspaceId
        ? { ...item, repositories: item.repositories.map((repo) => repo.id === session.repoId
          ? { ...repo, historyPaths: [...new Set([...repo.historyPaths, session.cwd, cwd])] } : repo) } : item),
    }));
  }

  async function stopSession(session: Session) {
    await invoke('stop_terminal', { id: session.id });
    setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setComposing((previous) => previous === session.id ? null : previous);
  }

  async function switchBranch(session: Session, branch: string, checkout: string | null) {
    if (starting.current.has(session.id)) throw new Error('Wait for the terminal to finish opening.');
    starting.current.add(session.id);
    try {
      const running = launches[session.id] && states[session.id]?.running !== false;
      if (running && !await ask(`Stop this terminal and switch to ${branch}?`, {
        title: 'Switch branch', kind: 'warning', okLabel: 'Switch branch', cancelLabel: 'Cancel',
      })) return;
      if (running) await stopSession(session);
      const cwd = await invoke<string>('checkout_switch_branch', { cwd: session.cwd, branch });
      if (cwd !== session.cwd) await changeCheckout(session, cwd);
      const repo = workspace?.repositories.find((item) => item.id === session.repoId);
      if (repo && checkout !== session.cwd) void refreshTrees(repo);
    } finally {
      starting.current.delete(session.id);
    }
  }

  async function moveSession(session: Session, cwd: string) {
    if (session.cwd === cwd) return;
    if (starting.current.has(session.id)) {
      setError('Wait for the terminal to finish opening.');
      return;
    }
    try {
      if (launches[session.id] && states[session.id]?.running !== false
        && !await ask('Stop the current terminal and move the session to this checkout?', { title: session.name, kind: 'warning' })) return;
      await stopSession(session);
      await changeCheckout(session, cwd);
      setOverlay(undefined);
    } catch (reason) { setError(String(reason)); }
  }

  useEffect(() => {
    function shortcuts(event: KeyboardEvent) {
      if (event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey && !event.isComposing
        && event.key.toLowerCase() === 't' && selected && selectedRepo && !overlay) {
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat && !starting.current.has(selected.id)) {
          void addSession(selectedRepo, selectedRepo.name + ' shell', selected.cwd, 'shell', null, false, selected.id);
        }
        return;
      }
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.key === 'Enter' && selected
        && (composing === selected.id || states[selected.id]?.canCompose)) {
        event.preventDefault();
        toggleComposer(selected.id);
      }
      if (event.metaKey && event.key === ',') {
        event.preventDefault();
        setOverlay({ type: 'settings' });
      }
    }
    window.addEventListener('keydown', shortcuts, true);
    return () => window.removeEventListener('keydown', shortcuts, true);
  });

  function toggleComposer(id: string) {
    if (composing === id) {
      setComposing(null);
      focusTerminal(id);
    } else {
      setComposing(id);
    }
  }

  if (!config) return <main className="load-screen">{error || 'Opening workspace…'}</main>;
  const overlayRepo = overlay && 'repoId' in overlay ? workspace?.repositories.find((repo) => repo.id === overlay.repoId) : undefined;
  const moving = overlay?.type === 'move' ? visible.find((session) => session.id === overlay.sessionId) : undefined;
  const closeOverlay = () => setOverlay(undefined);
  const layout = terminalRows(visible.length, width, config.layout);
  const layoutText = layout.length > 1 && new Set(layout).size > 1 ? layout.join(' + ') : `${layout[0]} × ${layout.length}`;

  return <div className="app-shell" onPointerDown={(event) => {
    if (!(event.target as HTMLElement).closest('.layout-picker')) setLayoutMenu(false);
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
          onReorder={(source, target) => { void update((previous) => {
            const groups = groupSessions(previous.sessions);
            const from = groups.findIndex((group) => group.some((session) => session.id === source));
            const to = groups.findIndex((group) => group.some((session) => session.id === target));
            const group = groups[from];
            if (!group || group[0]?.workspaceId !== groups[to]?.[0]?.workspaceId) return previous;
            if (from === to) {
              const start = group.findIndex((session) => session.id === source);
              const end = group.findIndex((session) => session.id === target);
              group.splice(end, 0, group.splice(start, 1)[0]!);
            } else {
              groups.splice(from, 1);
              groups.splice(to, 0, group);
            }
            return { ...previous, sessions: groups.flat() };
          }); }}
          items={groups.flat().flatMap((session) => {
            const repo = config.workspaces.find((item) => item.id === session.workspaceId)?.repositories.find((item) => item.id === session.repoId);
            if (!repo) return [];
            const inView = session.workspaceId === workspace?.id;
            return [{ id: session.id, group: repo.id, visible: inView, content: <SessionPanel session={session} repo={repo} request={launches[session.id]}
              live={states[session.id]} preferences={config.preferences} active={selected?.id === session.id}
              terminalFocus={terminalFocus?.id === session.id ? terminalFocus.request : undefined}
              visible={inView && (!maximized || maximized === session.id)} maximized={maximized === session.id} composer={composing === session.id}
              onFocus={() => focusSession(session.id)}
              onMaximize={() => setMaximized((value) => value === session.id ? null : session.id)}
              onClose={() => { void closeSession(session); }}
              onSwitchBranch={(branch, checkout) => switchBranch(session, branch, checkout)}
              onLaunchError={(message) => setStates((previous) => ({ ...previous, [session.id]: {
                status: 'error', message, threadId: null, turnId: null, canCompose: false, running: false,
              } }))}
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
