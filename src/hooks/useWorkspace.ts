import { desktopConnector } from '../connectors/desktopConnector';
import { activeWorkspace, createWorkspaceSaver, recentRepositories } from '../services/workspaceService';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { terminalConnector } from '../connectors/terminalConnector';
import { workspaceConnector } from '../connectors/workspaceConnector';
import { useEffect, useRef, useState } from 'react';
import { blankSettings } from '../shared/utils/workspace';
import { fileName } from '../shared/utils/files';
import type { Config, LaunchMode, LaunchRequest, LiveState, Repository, Session, WorkspaceFolder, Worktree } from '../shared/types/workspace';

const isMac = /Mac/.test(navigator.platform);

type Overlay =
  | { type: 'workspace' | 'settings' }
  | { type: 'history'; repoId?: string }
  | { type: 'repo' | 'worktree' | 'new'; repoId: string }
  | { type: 'move'; repoId: string; sessionId: string };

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
  const folderBusy = useRef(false);
  const [folderOperation, setFolderOperation] = useState<'choosing' | 'cloning'>();
  const closeRequests = useRef(0);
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
  const workspace = config && activeWorkspace(config);
  const groups = groupSessions(config?.sessions ?? []);
  const visible = groups.flat().filter((session) => session.workspaceId === workspace?.id);
  const recent = config && !visible.length ? recentRepositories(config) : [];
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
      const restored = { ...loaded, activeWorkspace: activeWorkspace(loaded)?.id ?? '' };
      current.current = restored;
      setConfig(restored);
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

  function openOverlay(type: 'new' | 'repo' | 'history' | 'worktree', repo: Repository) {
    setRepoMenu(null);
    if (!repo.plainFolder && type === 'new') void refreshTrees(repo);
    setOverlay({ type, repoId: repo.id });
  }

  async function addFolder({ path, plainFolder }: WorkspaceFolder, workspaceId = workspace?.id) {
    const lastOpenedAt = Date.now();
    const repo: Repository = {
      id: crypto.randomUUID(), path, name: fileName(path), expanded: true, plainFolder, lastOpenedAt, historyPaths: [], settings: blankSettings,
    };
    const targetId = workspaceId ?? 'default';
    await update((previous) => {
      const target = previous.workspaces.find((item) => item.id === targetId);
      if (!target) {
        return { ...previous, activeWorkspace: targetId, workspaces: [...previous.workspaces, { id: targetId, name: 'Workspace', repositories: [repo] }] };
      }
      const existing = target.repositories.find((item) => item.path === path);
      const repositories = existing
        ? target.repositories.map((item) => item === existing ? { ...item, plainFolder, lastOpenedAt } : item)
        : [...target.repositories, repo];
      return { ...previous, workspaces: previous.workspaces.map((item) => item.id === targetId
        ? { ...item, repositories } : item) };
    });
    const saved = current.current?.workspaces.find((item) => item.id === targetId)?.repositories.find((item) => item.path === path);
    return { workspaceId: targetId, repo: saved ?? repo };
  }

  async function openRepository({ workspaceId, repo }: { workspaceId: string; repo: Repository }) {
    const session = current.current?.sessions.find((item) => item.workspaceId === workspaceId && item.repoId === repo.id && item.cwd === repo.path);
    if (session) focusTerminal(session.id);
    else await addSession(repo, repo.name, repo.path, 'codex', null, false, undefined, workspaceId);
  }

  async function cloneRepository(url: string) {
    if (folderBusy.current) return false;
    folderBusy.current = true;
    setFolderOperation('choosing');
    setError('');
    try {
      const parent = await desktopConnector.choose({ directory: true, title: 'Choose clone location' });
      if (typeof parent !== 'string') return false;
      setFolderOperation('cloning');
      const folder = await workspaceConnector.cloneRepository(url, parent);
      try {
        await openRepository(await addFolder(folder));
      } catch {
        setError(`Cloned to ${folder.path}. Use Open from Folder to add it to the workspace.`);
      }
      return true;
    } catch (reason) {
      setError(String(reason));
      return false;
    } finally {
      folderBusy.current = false;
      setFolderOperation(undefined);
    }
  }

  async function openFolder(startSession = false, path?: string) {
    if (folderBusy.current) return;
    folderBusy.current = true;
    setFolderOperation('choosing');
    setError('');
    try {
      const chosen = path ?? await desktopConnector.choose({ directory: true, title: 'Open from Folder' });
      if (typeof chosen !== 'string') return;
      const folder = await workspaceConnector.openFolder(chosen);
      const entry = await addFolder(folder);
      if (startSession) await openRepository(entry);
    } catch (reason) { setError(String(reason)); }
    finally {
      folderBusy.current = false;
      setFolderOperation(undefined);
    }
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
      if (launches[session.id]) await terminalConnector.stop(session.id);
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

  async function addSession(repo: Repository, name: string, cwd: string, mode: LaunchMode, threadId: string | null = null, fork = false, after?: string, workspaceId = workspace?.id) {
    if (!workspaceId) return;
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
      const session: Session = { id: crypto.randomUUID(), repoId: repo.id, workspaceId, name, cwd, threadId: fork ? null : threadId };
      setOverlay(undefined);
      await update((previous) => {
        if (!previous.workspaces.some((item) => item.id === workspaceId && item.repositories.some((itemRepo) => itemRepo.id === repo.id))) {
          throw new Error('Open a folder in this workspace first.');
        }
        if (previous.sessions.filter((item) => item.workspaceId === workspaceId).length >= 6) {
          throw new Error('Close a session to make room in this workspace.');
        }
        const sessions = groupsForInsert(previous.sessions, session, after);
        return {
          ...previous, sessions,
          workspaces: previous.workspaces.map((item) => item.id === workspaceId
            ? { ...item, repositories: item.repositories.map((itemRepo) => itemRepo.id === repo.id
              ? { ...itemRepo, expanded: true, lastOpenedAt: Date.now(), historyPaths: [...new Set([...itemRepo.historyPaths, cwd])] } : itemRepo) }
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
      return false;
    }
    starting.current.add(session.id);
    try {
      if (!await terminalConnector.stop(session.id, true)) {
        const confirmed = await desktopConnector.confirm('Close this terminal and stop the active Codex prompt?', {
          title: session.name, kind: 'warning', okLabel: 'Close session', cancelLabel: 'Cancel',
        });
        if (!confirmed) return false;
        await terminalConnector.stop(session.id);
      }
      await update((previous) => ({ ...previous, sessions: previous.sessions.filter((item) => item.id !== session.id) }));
      setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      setMaximized((value) => value === session.id ? null : value);
      setComposing((value) => value === session.id ? null : value);
      if (nextTerminal && current.current?.activeWorkspace === session.workspaceId) focusTerminal(nextTerminal);
      return true;
    } catch (reason) {
      setError(String(reason));
      return false;
    }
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
    async function closeSelectedTerminal(session: Session) {
      const { workspaceId } = session;
      let id = session.id;
      try {
        while (closeRequests.current > 0 && current.current?.activeWorkspace === workspaceId) {
          const sessions = groupSessions(current.current.sessions).flat().filter((item) => item.workspaceId === workspaceId);
          const index = sessions.findIndex((item) => item.id === id);
          const next = sessions[index + 1] ?? sessions[index - 1];
          const target = sessions[index];
          if (!target || !await closeSession(target, next?.id)) break;
          closeRequests.current -= 1;
          if (!next) break;
          id = next.id;
        }
      } finally {
        closeRequests.current = 0;
      }
    }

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
      const close = primary || (isMac && event.ctrlKey && !event.metaKey);
      if (close && !event.altKey && !event.shiftKey && !event.isComposing && key === 'w') {
        event.preventDefault();
        event.stopPropagation();
        if (event.repeat || !selected || overlay || closeRequests.current >= visible.length) return;
        closeRequests.current += 1;
        if (closeRequests.current === 1) void closeSelectedTerminal(selected);
        return;
      }
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.key === 'Enter' && selected
        && (composing === selected.id || states[selected.id]?.canCompose)) {
        event.preventDefault();
        toggleComposer(selected.id);
      }
      if (event.metaKey && event.key === ',' && !overlay) {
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

  return { config, folderOperation, cloneRepository, focusSession, focusTerminal, setMaximized, maximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, recent, selected, selectedRepo, update, refreshTrees, openOverlay, openFolder, editRepo, launch, addSession, closeSession, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, finishLaunch, reorderSession };
}
