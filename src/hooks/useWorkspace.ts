import { desktopConnector } from '../connectors/desktopConnector';
import { createWorkspaceSaver } from '../services/workspaceService';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { terminalConnector } from '../connectors/terminalConnector';
import { workspaceConnector } from '../connectors/workspaceConnector';
import { useEffect, useRef, useState } from 'react';
import { blankSettings } from '../shared/utils/workspace';
import { fileName } from '../shared/utils/files';
import type { Config, LaunchMode, LaunchRequest, LiveState, Repository, Session, Workspace, Worktree } from '../shared/types/workspace';

const isMac = /Mac/.test(navigator.platform);

type Overlay =
  | { type: 'workspace' | 'settings' }
  | { type: 'repo' | 'history' | 'worktree' | 'new'; repoId: string; cwd?: string }
  | { type: 'move'; repoId: string; sessionId: string };

function addRepositoryTo(workspace: Workspace, repo: Repository): Workspace {
  if (workspace.repositories.some((item) => item.path === repo.path)) {
    throw new Error('This repository is already in the workspace.');
  }
  return { ...workspace, repositories: [...workspace.repositories, repo] };
}

export function groupSessions(sessions: Session[]) {
  const groups = new Map<string, Session[]>();
  for (const session of sessions) {
    const key = JSON.stringify([session.workspaceId, session.repoId]);
    const group = groups.get(key) ?? [];
    if (!groups.has(key)) groups.set(key, group);
    group.push(session);
  }
  return [...groups.values()];
}

export function useWorkspace() {
  const [config, setConfig] = useState<Config>();
  const current = useRef<Config | undefined>(undefined);
  const [save] = useState(() => createWorkspaceSaver(workspaceConnector.save));
  const starting = useRef(new Set<string>());
  const [focus, setFocus] = useState<string | null>(null);
  const [terminalFocus, setTerminalFocus] = useState<{ id: string; request: number }>();
  const [maximized, setMaximized] = useState<string | null>(null);
  const [composing, setComposing] = useState<string | null>(null);
  const [launches, setLaunches] = useState<Record<string, LaunchRequest>>({});
  const [states, setStates] = useState<Record<string, LiveState>>({});
  const treeRequests = useRef(new Map<string, symbol>());
  const [trees, setTrees] = useState<Record<string, Worktree[]>>({});
  const [overlay, setOverlay] = useState<Overlay>();
  const [repoMenu, setRepoMenu] = useState<string | null>(null);
  const [error, setError] = useState('');
  const saveFailure = useRef('');
  const [width, setWidth] = useState(1200);
  const workspaceSurface = useRef<HTMLElement>(null);
  const workspace = config?.workspaces.find((item) => item.id === config.activeWorkspace);
  const groups = groupSessions(config?.sessions ?? []);
  const visible = groups.flat().filter((session) => session.workspaceId === workspace?.id);
  const selected = visible.find((session) => session.id === focus) ?? visible[0];
  const selectedRepo = workspace?.repositories.find((repo) => repo.id === selected?.repoId) ?? workspace?.repositories[0];

  function update(edit: (previous: Config) => Config) {
    const task = save(edit, () => current.current, (next) => {
      current.current = next;
      setConfig(next);
    });
    void task.then(() => {
      const previous = saveFailure.current;
      saveFailure.current = '';
      if (previous) setError((message) => message === previous ? '' : message);
    }, (reason) => {
      saveFailure.current = String(reason);
      setError(saveFailure.current);
    });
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
    void workspaceConnector.load().then((loaded) => {
      if (disposed) return;
      current.current = loaded;
      setConfig(loaded);
    }).catch((reason) => setError(String(reason)));

    const listeners = [
      workspaceConnector.onSessionState(({ id, state, running }) => {
        if (disposed) return;
        setStates((previous) => ({ ...previous, [id]: { ...state, running } }));
        if (state.threadId && current.current) {
          const saved = state.savedThreadId;
          if (!current.current.sessions.some((item) => item.id === id && item.threadId !== saved)) return;
          const next = { ...current.current, sessions: current.current.sessions.map((item) =>
            item.id === id ? { ...item, threadId: saved } : item) };
          current.current = next;
          setConfig(next);
        }
      }),
      workspaceConnector.onFocus((id) => { if (!disposed) focusTerminal(id); }),
      workspaceConnector.onError((message) => { if (!disposed) setError(message); }),
    ];
    for (const listener of listeners) {
      void listener.catch((reason) => { if (!disposed) setError(String(reason)); });
    }
    return () => {
      disposed = true;
      for (const listener of listeners) void listener.then((off) => off(), () => undefined);
    };
  }, []);

  useEffect(() => {
    const surface = workspaceSurface.current;
    if (!surface) return;
    const observer = new ResizeObserver(([entry]) => { if (entry) setWidth(entry.contentRect.width); });
    observer.observe(surface);
    return () => observer.disconnect();
  }, [!!config]);

  function refreshTrees(repo: Repository) {
    const request = Symbol();
    treeRequests.current.set(repo.id, request);
    return workspaceConnector.worktrees(repo.path, true)
      .then((list) => {
        if (treeRequests.current.get(repo.id) === request) setTrees((old) => ({ ...old, [repo.id]: list }));
        return list;
      })
      .catch((reason) => {
        if (treeRequests.current.get(repo.id) === request) setError(String(reason));
        return [];
      })
      .finally(() => { if (treeRequests.current.get(repo.id) === request) treeRequests.current.delete(repo.id); });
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
      const chosen = await desktopConnector.choose({ directory: true, title: 'Add local repository' });
      if (typeof chosen !== 'string') return;
      const path = await workspaceConnector.repositoryRoot(chosen);
      const repo = { id: crypto.randomUUID(), path, name: fileName(path), expanded: true, historyPaths: [], settings: blankSettings };
      await update((previous) => ({ ...previous, workspaces: previous.workspaces.map((item) =>
        item.id === workspace.id ? addRepositoryTo(item, repo) : item) }));
      if (current.current?.activeWorkspace === workspace.id) openOverlay('new', repo);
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
    let requested = false;
    try {
      let cwd = session.cwd;
      let repo: Repository | undefined;
      if (mode === 'codex') {
        repo = current.current?.workspaces.find((item) => item.id === session.workspaceId)
          ?.repositories.find((item) => item.id === session.repoId);
        if (!repo) throw new Error('Repository no longer exists.');
        cwd = await workspaceConnector.prepareAgentCheckout(repo.path, cwd, session.name);
      }
      if (launches[session.id]) await terminalConnector.stop(session.id);
      if (cwd !== session.cwd) {
        await changeCheckout(session, cwd, session.threadId);
        if (repo) void refreshTrees(repo);
      }
      setStates((previous) => ({ ...previous, [session.id]: { status: 'idle', threadId: null, savedThreadId: null, turnId: null, message: null, canCompose: false } }));
      requested = true;
      setLaunches((previous) => ({ ...previous, [session.id]: { mode, threadId, fork, key: crypto.randomUUID() } }));
      focusTerminal(session.id);
    } catch (reason) { setError(String(reason)); }
    finally { if (!requested) starting.current.delete(session.id); }
  }

  function finishLaunch(id: string, error?: string) {
    starting.current.delete(id);
    if (error) {
      setStates((previous) => ({ ...previous, [id]: {
        status: 'error', message: error, threadId: null, savedThreadId: null, turnId: null, canCompose: false, running: false,
      } }));
    }
  }

  async function addSession(repo: Repository, name: string, cwd: string, mode: LaunchMode, threadId: string | null = null, fork = false, after?: string) {
    if (!workspace) return;
    try {
      if (threadId && !fork) {
        const existing = current.current?.sessions.find((session) =>
          session.threadId === threadId || states[session.id]?.threadId === threadId);
        if (existing) {
          focusSession(existing.id);
          const running = launches[existing.id] && states[existing.id]?.running !== false
            && states[existing.id]?.status !== 'disconnected';
          if (!running || (launches[existing.id]?.mode !== 'codex'
            && await desktopConnector.confirm('Stop this terminal and resume the Codex conversation?', { title: existing.name, kind: 'warning', okLabel: 'Resume Codex', cancelLabel: 'Cancel' }))) {
            void launch(existing, 'codex', threadId);
          }
          setOverlay(undefined);
          return;
        }
      }
      const session: Session = { id: crypto.randomUUID(), repoId: repo.id, workspaceId: workspace.id, name, cwd, threadId: fork ? null : threadId };
      setOverlay(undefined);
      setMaximized(null);
      await update((previous) => {
        if (previous.sessions.filter((item) => item.workspaceId === workspace.id).length >= 6) {
          throw new Error('Close a session to make room in this workspace.');
        }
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

  async function closeSession(session: Session, nextTerminal?: string) {
    if (starting.current.has(session.id)) {
      setError('Wait for the terminal to finish opening.');
      return;
    }
    starting.current.add(session.id);
    try {
      if (!await terminalConnector.stop(session.id, true)) {
        const confirmed = await desktopConnector.confirm('Close this terminal and stop the active Codex prompt?', {
          title: session.name, kind: 'warning', okLabel: 'Close session', cancelLabel: 'Cancel',
        });
        if (!confirmed) return;
        await terminalConnector.stop(session.id);
      }
      await update((previous) => ({ ...previous, sessions: previous.sessions.filter((item) => item.id !== session.id) }));
      setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      if (maximized === session.id) setMaximized(null);
      if (composing === session.id) setComposing(null);
      if (nextTerminal) focusTerminal(nextTerminal);
    } catch (reason) { setError(String(reason)); }
    finally { starting.current.delete(session.id); }
  }

  async function removeWorktree(repo: Repository, tree: Worktree) {
    try {
      if (current.current?.sessions.some((session) => session.cwd === tree.path)) {
        setError('Close the sessions assigned to this worktree first.');
        return;
      }
      const description = tree.dirty ? 'This worktree contains uncommitted or ignored files. Remove it and discard those files?' : 'Remove this worktree?';
      if (!await desktopConnector.confirm(description, { title: fileName(tree.path), kind: 'warning', okLabel: 'Remove worktree', cancelLabel: 'Cancel' })) return;
      await workspaceConnector.removeWorktree(repo.path, tree.path, true, tree.dirty === true);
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
    await terminalConnector.stop(session.id);
    setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setComposing((previous) => previous === session.id ? null : previous);
  }

  async function switchBranch(session: Session, branch: string, checkout: string | null) {
    if (starting.current.has(session.id)) throw new Error('Wait for the terminal to finish opening.');
    starting.current.add(session.id);
    try {
      const running = launches[session.id] && states[session.id]?.running !== false;
      if (running && !await desktopConnector.confirm(`Stop this terminal and switch to ${branch}?`, {
        title: 'Switch branch', kind: 'warning', okLabel: 'Switch branch', cancelLabel: 'Cancel',
      })) return false;
      if (running) await stopSession(session);
      const cwd = await checkoutConnector.switchBranch(session.cwd, branch);
      if (cwd !== session.cwd) await changeCheckout(session, cwd);
      const repo = workspace?.repositories.find((item) => item.id === session.repoId);
      if (repo && checkout !== session.cwd) void refreshTrees(repo);
      return true;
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
    starting.current.add(session.id);
    try {
      if (launches[session.id] && states[session.id]?.running !== false
        && !await desktopConnector.confirm('Stop the current terminal and move the session to this checkout?', { title: session.name, kind: 'warning', okLabel: 'Move session', cancelLabel: 'Cancel' })) return;
      await stopSession(session);
      await changeCheckout(session, cwd);
      setOverlay(undefined);
    } catch (reason) { setError(String(reason)); }
    finally { starting.current.delete(session.id); }
  }

  useEffect(() => {
    function shortcuts(event: KeyboardEvent) {
      const primary = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      const key = event.key.toLowerCase();
      if (primary && !event.altKey && !event.shiftKey && !event.isComposing && key === 't') {
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat && selected && selectedRepo && !overlay && !starting.current.has(selected.id)) {
          void addSession(selectedRepo, selectedRepo.name + ' shell', selected.cwd, 'shell', null, false, selected.id);
        }
        return;
      }
      if (isMac && primary && !event.altKey && !event.shiftKey && !event.isComposing && key === 'w') {
        event.preventDefault();
        event.stopPropagation();
        if (event.repeat) return;
        if (selected && visible.length > 1 && !overlay) {
          const index = visible.indexOf(selected);
          void closeSession(selected, (visible[index + 1] ?? visible[index - 1])?.id);
        } else {
          void desktopConnector.closeWindow().catch((reason) => setError(String(reason)));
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

  function reorderSession(source: string, target: string) {
    void update((previous) => {
      const groups = groupSessions(previous.sessions);
      const from = groups.findIndex((group) => group.some((session) => session.id === source));
      const to = groups.findIndex((group) => group.some((session) => session.id === target));
      const group = groups[from];
      if (!group || group[0]?.workspaceId !== groups[to]?.[0]?.workspaceId) return previous;
      if (from === to) {
        const start = group.findIndex((session) => session.id === source);
        const end = group.findIndex((session) => session.id === target);
        const [session] = group.splice(start, 1);
        if (!session) return previous;
        group.splice(end, 0, session);
      } else {
        groups.splice(from, 1);
        groups.splice(to, 0, group);
      }
      return { ...previous, sessions: groups.flat() };
    });
  }

  function toggleComposer(id: string) {
    if (composing === id) {
      setComposing(null);
      focusTerminal(id);
    } else {
      setComposing(id);
    }
  }

  return { config, focusSession, focusTerminal, setMaximized, maximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, selected, selectedRepo, update, refreshTrees, openOverlay, addRepository, editRepo, launch, addSession, closeSession, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, finishLaunch, reorderSession };
}
