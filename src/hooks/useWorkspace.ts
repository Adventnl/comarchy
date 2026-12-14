import { desktopConnector } from '../connectors/desktopConnector';
import { activeWorkspace, createWorkspaceSaver, recentRepositories } from '../services/workspaceService';
import { checkoutConnector } from '../connectors/checkoutConnector';
import { terminalConnector } from '../connectors/terminalConnector';
import { workspaceConnector } from '../connectors/workspaceConnector';
import { useEffect, useRef, useState } from 'react';
import { blankSettings } from '../shared/utils/workspace';
import { fileName } from '../shared/utils/files';
import { COMARCHY_AGENT_ID } from '../shared/types/workspace';
import type { CloneOutput, Config, LaunchMode, LaunchRequest, LiveState, Repository, Session, Tab, TerminalSnapshot, WorkspaceFolder, Worktree } from '../shared/types/workspace';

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
  const [folderOperation, setFolderOperation] = useState(false);
  const [cloneOutput, setCloneOutput] = useState<CloneOutput>();
  const closeRequests = useRef(0);
  const closingBatch = useRef(false);
  const removing = useRef(false);
  const [removingRepositories, setRemovingRepositories] = useState(false);
  const [terminalSelection, setTerminalSelection] = useState<{ workspaceId: string; ids: string[] }>();
  const [terminalFocus, setTerminalFocus] = useState<{ id: string; request: number }>();
  const [sessionViews, setSessionViews] = useState<Record<string, { tab: Tab }>>({});
  const [maximized, setMaximized] = useState<string | null>(null);
  const [composing, setComposing] = useState<string | null>(null);
  const [launches, setLaunches] = useState<Record<string, LaunchRequest>>({});
  const generations = useRef(new Map<string, string>());
  const [states, setStates] = useState<Record<string, LiveState>>({});
  const treeRequests = useRef(new Map<string, symbol>());
  const [trees, setTrees] = useState<Record<string, Worktree[]>>({});
  const [overlay, setOverlay] = useState<Overlay>();
  const [repoMenu, setRepoMenu] = useState<string | null>(null);
  const [error, setError] = useState('');
  const saveFailure = useRef('');
  const [width, setWidth] = useState(1200);
  const workspaceSurface = useRef<HTMLDivElement>(null);
  const workspace = config && activeWorkspace(config);
  const groups = groupSessions(config?.sessions ?? []);
  const visible = groups.flat().filter((session) => session.workspaceId === workspace?.id);
  const recent = config && !visible.length ? recentRepositories(config) : [];
  const selected = visible.find((session) => session.id === focus) ?? visible[0];
  const selectedRepo = workspace?.repositories.find((repo) => repo.id === selected?.repoId) ?? workspace?.repositories[0];
  const selectedTerminals = terminalSelection?.workspaceId === workspace?.id
    ? visible.filter((session) => terminalSelection?.ids.includes(session.id)) : [];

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
    let presentationRevision = 0;
    const load = (loaded: Config) => {
      if (disposed || (current.current && current.current.revision >= loaded.revision)) return;
      const restored = { ...loaded, activeWorkspace: activeWorkspace(loaded)?.id ?? '' };
      current.current = restored;
      setConfig(restored);
      const ids = new Set(loaded.sessions.map(({ id }) => id));
      ids.add(COMARCHY_AGENT_ID);
      for (const id of generations.current.keys()) {
        if (!ids.has(id)) generations.current.delete(id);
      }
      setLaunches((previous) => Object.fromEntries(Object.entries(previous).filter(([id]) => ids.has(id))));
      setStates((previous) => Object.fromEntries(Object.entries(previous).filter(([id]) => ids.has(id))));
      setSessionViews((previous) => Object.fromEntries(Object.entries(previous).filter(([id]) => ids.has(id))));
    };
    const attach = ({ id, token, mode, state, running }: TerminalSnapshot, initial = false) => {
      if (disposed) return;
      if (initial && generations.current.has(id)) return;
      generations.current.set(id, token);
      setLaunches((previous) => initial && previous[id] ? previous : {
        ...previous, [id]: { mode, key: token, threadId: null, fork: false, attach: true },
      });
      setStates((previous) => initial && previous[id] ? previous : { ...previous, [id]: { ...state, running } });
    };

    const listeners = [
      workspaceConnector.onChange(load),
      workspaceConnector.onTerminalStarted((terminal) => attach(terminal)),
      workspaceConnector.onPresentation(({ id, action, tab, revision }) => {
        if (disposed || revision <= presentationRevision) return;
        presentationRevision = revision;
        if (action === 'session select') {
          setFocus(id);
          setMaximized((previous) => previous === id ? previous : null);
          setTerminalFocus((previous) => ({ id, request: (previous?.request ?? 0) + 1 }));
        }
        if (action === 'session maximize') { setFocus(id); setMaximized(id); }
        if (action === 'session restore') setMaximized(null);
        if (tab) {
          setFocus(id);
          setMaximized((previous) => previous === id ? previous : null);
          setSessionViews((previous) => ({ ...previous, [id]: { tab } }));
        }
      }),
      workspaceConnector.onSessionState(({ id, token, state, running }) => {
        if (disposed) return;
        const generation = generations.current.get(id);
        if (generation && generation !== token) return;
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
    void Promise.all(listeners)
      .then(() => Promise.all([workspaceConnector.load(), workspaceConnector.terminals(), workspaceConnector.presentation()] as const))
      .then(([loaded, terminals, presentation]) => {
        if (disposed) return;
        load(loaded);
        for (const terminal of terminals) attach(terminal, true);
        if (presentation.revision <= presentationRevision) return;
        presentationRevision = presentation.revision;
        setFocus(presentation.focused);
        setMaximized(presentation.maximized);
        setSessionViews(Object.fromEntries(Object.entries(presentation.views).map(([id, tab]) => [id, { tab }])));
      })
      .catch((reason) => { if (!disposed) setError(String(reason)); });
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
    setFolderOperation(true);
    setError('');
    try {
      const parent = await desktopConnector.choose({ directory: true, title: 'Choose clone location' });
      if (typeof parent !== 'string') return false;
      const startedAt = performance.now();
      setCloneOutput({ url, startedAt, lastOutputAt: startedAt, lines: [] });
      function updateOutput(update: (output: CloneOutput) => CloneOutput) {
        setCloneOutput((output) => output?.startedAt === startedAt ? update(output) : output);
      }
      let folder: WorkspaceFolder;
      try {
        folder = await workspaceConnector.cloneRepository(url, parent, (line) => {
          const lastOutputAt = performance.now();
          updateOutput((output) => ({ ...output, lastOutputAt, lines: [...output.lines.slice(-99), line] }));
        });
      } catch (reason) {
        updateOutput((output) => ({ ...output, result: { type: 'error', message: String(reason) } }));
        return false;
      }
      updateOutput((output) => ({ ...output, result: { type: 'success', path: folder.path } }));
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
      setFolderOperation(false);
    }
  }

  async function openFolder(startSession = false, path?: string) {
    if (folderBusy.current) return;
    folderBusy.current = true;
    setFolderOperation(true);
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
      setFolderOperation(false);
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

  async function launch(session: Pick<Session, 'id'>, mode: LaunchMode, threadId: string | null = null, fork = false) {
    if (starting.current.has(session.id)) return;
    starting.current.add(session.id);
    let requested = false;
    try {
      if (launches[session.id]) await terminalConnector.stop(session.id);
      setStates((previous) => ({ ...previous, [session.id]: { status: 'idle', threadId: null, savedThreadId: null, turnId: null, message: null, canCompose: false } }));
      requested = true;
      const key = crypto.randomUUID();
      generations.current.set(session.id, key);
      setLaunches((previous) => ({ ...previous, [session.id]: { mode, threadId, fork, key } }));
      if (session.id !== COMARCHY_AGENT_ID) focusTerminal(session.id);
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
        if (previous.sessions.filter((item) => item.workspaceId === workspaceId).length >= 10) {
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
      if (!await terminalConnector.stop(session.id, true, true)) {
        const confirmed = await desktopConnector.confirm('Close this terminal and stop the active Codex prompt?', {
          title: session.name, kind: 'warning', okLabel: 'Close session', cancelLabel: 'Cancel',
        });
        if (!confirmed) return false;
        await terminalConnector.stop(session.id, false, true);
      }
      setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
      generations.current.delete(session.id);
      await update((previous) => ({ ...previous, sessions: previous.sessions.filter((item) => item.id !== session.id) }));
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

  async function removeRepositories(ids: string[]) {
    if (!workspace || !ids.length || removing.current || closingBatch.current || closeRequests.current) return false;
    const workspaceId = workspace.id;
    const targets = new Set(ids);
    const assigned = (session: Session) => session.workspaceId === workspaceId && targets.has(session.repoId);
    removing.current = true;
    setRemovingRepositories(true);
    try {
      for (const session of current.current?.sessions.filter(assigned) ?? []) {
        if (!await closeSession(session)) return false;
      }
      await update((previous) => {
        if (previous.sessions.some(assigned)) throw new Error('Close the remaining terminals and try removing these folders again.');
        return {
          ...previous,
          workspaces: previous.workspaces.map((item) => item.id === workspaceId
            ? { ...item, repositories: item.repositories.filter((repo) => !targets.has(repo.id)) } : item),
        };
      });
      setRepoMenu((id) => id && targets.has(id) ? null : id);
      return true;
    } catch (reason) {
      setError(String(reason));
      return false;
    } finally {
      removing.current = false;
      setRemovingRepositories(false);
    }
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
    await terminalConnector.stop(session.id, false, true);
    setLaunches((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setStates((previous) => { const next = { ...previous }; delete next[session.id]; return next; });
    setComposing((previous) => previous === session.id ? null : previous);
  }

  async function switchBranch(session: Session, branch: string, checkout: string | null, onProgress: (line: string) => void) {
    if (starting.current.has(session.id)) throw new Error('Wait for the terminal to finish opening.');
    starting.current.add(session.id);
    try {
      const running = launches[session.id] && states[session.id]?.running !== false;
      if (running && !await desktopConnector.confirm(`Stop this terminal and switch to ${branch}?`, {
        title: 'Switch branch', kind: 'warning', okLabel: 'Switch branch', cancelLabel: 'Cancel',
      })) return false;
      if (running) await stopSession(session);
      const cwd = await checkoutConnector.switchBranch(session.cwd, branch, onProgress);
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
    async function closeTerminals(sessions: Session[]) {
      closingBatch.current = true;
      try {
        for (const session of sessions) {
          if (!await closeSession(session)) break;
        }
      } finally {
        closingBatch.current = false;
      }
    }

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
      const control = event.ctrlKey && !event.metaKey;
      const key = event.key.toLowerCase();
      const target = event.target instanceof Element ? event.target : null;
      const header = target?.closest('.session-header');
      const editing = target?.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"]), .terminal-area');
      if (event.isComposing) return;
      if (!overlay && header && !event.altKey && !event.shiftKey && (primary || control) && key === 'a' && workspace) {
        event.preventDefault();
        if (!event.repeat) setTerminalSelection({ workspaceId: workspace.id, ids: visible.map(({ id }) => id) });
        return;
      }
      if (!overlay && selectedTerminals.length && key === 'escape' && header) {
        clearTerminalSelection();
      }
      if (primary && !event.altKey && !event.shiftKey && key === 't') {
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat && selected && selectedRepo && !overlay && !starting.current.has(selected.id)) {
          void addSession(selectedRepo, selectedRepo.name + ' shell', selected.cwd, 'shell', null, false, selected.id);
        }
        return;
      }
      if (key === 'w' && !target?.closest('.workspace-browser') && !event.altKey && ((event.shiftKey && primary)
        || (!event.shiftKey && (primary || control) && (!control || !editing)))) {
        event.preventDefault();
        event.stopPropagation();
        if (event.repeat || !selected || overlay || closingBatch.current || removing.current) return;
        const batch = event.shiftKey ? visible : header ? selectedTerminals : [];
        if (batch.length) {
          if (!closeRequests.current) void closeTerminals(batch);
          return;
        }
        if (closeRequests.current >= visible.length) return;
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

  function clearTerminalSelection() {
    setTerminalSelection(undefined);
  }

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

  return { config, folderOperation, cloneOutput, dismissCloneOutput: () => setCloneOutput(undefined), cloneRepository, focusSession, focusTerminal, setMaximized, maximized, composing, launches, states, trees, overlay, setOverlay, repoMenu, setRepoMenu, error, setError, width, workspaceSurface, workspace, groups, visible, recent, selected, selectedRepo, selectedTerminals, clearTerminalSelection, update, refreshTrees, openOverlay, openFolder, editRepo, launch, addSession, closeSession, removeRepositories, removingRepositories, removeWorktree, switchBranch, moveSession, toggleComposer, terminalFocus, sessionViews, finishLaunch, reorderSession };
}
