import { ChevronRight, Clock3, FolderGit2, FolderOpen, GitFork, History, Play, Search } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useHistory, useHistoryDetail, useHistoryWorktrees } from '../../hooks/useHistory';
import type { HistoryThread, Repository, Session, Workspace } from '../../shared/types/workspace';
import { Dialog } from './Dialogs';
import { Disclosure } from '../motion/Disclosure';
import { Presence } from '../motion/Presence';

interface HistoryRepository {
  repo: Repository;
  workspaceId: string;
  workspaceName: string;
  cwds: string[];
}

interface HistoryDialogProps {
  workspaces: Workspace[];
  sessions: Session[];
  initialRepoId?: string;
  onClose: () => void;
  onNew: (repo: Repository, workspaceId: string) => void;
  onOpen: (repo: Repository, workspaceId: string, thread: HistoryThread, fork: boolean) => void;
}

export function HistoryDialog({ workspaces, sessions, initialRepoId, onClose, onNew, onOpen }: HistoryDialogProps) {
  const [view, setView] = useState<'recent' | 'repository'>(initialRepoId ? 'repository' : 'recent');
  const [included, setIncluded] = useState<Set<string> | null>(initialRepoId ? new Set([initialRepoId]) : null);
  const [expanded, setExpanded] = useState(initialRepoId);
  const [query, setQuery] = useState('');
  const list = useRef<HTMLDivElement>(null);
  const allCheckbox = useRef<HTMLInputElement>(null);
  const sessionsByRepo = new Map<string, Session[]>();
  for (const session of sessions) {
    const group = sessionsByRepo.get(session.repoId) ?? [];
    group.push(session);
    sessionsByRepo.set(session.repoId, group);
  }
  const repositories = workspaces.flatMap((workspace) => workspace.repositories.map((repo): HistoryRepository => ({
    repo,
    workspaceId: workspace.id,
    workspaceName: workspace.name,
    cwds: [repo.path, ...repo.historyPaths, ...(sessionsByRepo.get(repo.id) ?? []).map((session) => session.cwd)],
  }))).sort((left, right) => left.repo.name.localeCompare(right.repo.name) || left.repo.path.localeCompare(right.repo.path));
  const scoped = repositories.filter(({ repo }) => !included || included.has(repo.id));
  const all = scoped.length === repositories.length;
  const single = scoped.length === 1 ? scoped[0] : undefined;
  const group = scoped.find(({ repo }) => repo.id === (expanded ?? single?.repo.id));
  const scopeKey = JSON.stringify(scoped.map(({ repo }) => repo.id));
  const search = query.trim();
  const visibleRepositories = view === 'recent' ? scoped : group ? [group] : [];
  const worktrees = useHistoryWorktrees(visibleRepositories.filter(({ repo }) => !repo.plainFolder).map(({ repo }) => repo.path));

  useEffect(() => {
    if (allCheckbox.current) allCheckbox.current.indeterminate = !all && scoped.length > 0;
  }, [all, scoped.length]);

  useEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [view, scopeKey, search]);

  function toggleRepository(id: string) {
    const next = new Set(scoped.map(({ repo }) => repo.id));
    if (!next.delete(id)) next.add(id);
    setIncluded(next.size === repositories.length ? null : next);
  }

  return <Dialog title="History" onClose={onClose} wide>
    <div className="history-toolbar">
      <label className="search-box"><Search /><input autoFocus placeholder="Search conversations" value={query}
        aria-label="Search conversations" onChange={(event) => setQuery(event.target.value)} /></label>
      <select aria-label="History view" value={view} onChange={(event) => {
        setView(event.target.value === 'repository' ? 'repository' : 'recent');
      }}>
        <option value="recent">Recent</option>
        <option value="repository">By repository</option>
      </select>
      {single && <button className="text-button" onClick={() => onNew(single.repo, single.workspaceId)}><Play /> New conversation</button>}
    </div>
    <Disclosure className="history-filter" label={all ? 'All repositories' : single ? single.repo.name : `${scoped.length} repositories selected`}>
      <div className="history-filter-options" role="group" aria-label="Repositories">
        <label><input type="checkbox" ref={allCheckbox} checked={all} onChange={() => setIncluded(all ? new Set() : null)} />All repositories</label>
        {repositories.map(({ repo, workspaceName }) => <label key={repo.id} title={repo.path}>
          <input type="checkbox" checked={!included || included.has(repo.id)} onChange={() => toggleRepository(repo.id)} />
          <span>{repo.name}{workspaces.length > 1 && <> <small>{workspaceName}</small></>}</span>
        </label>)}
      </div>
    </Disclosure>
    <div className="history-list" ref={list}>
      {!scoped.length ? <p className="list-note">Select repositories to see their conversations.</p>
        : view === 'recent' ? <HistoryFeed key={scopeKey} repositories={scoped} worktrees={worktrees}
          sessions={sessions} query={search} showRepository onOpen={onOpen} />
        : scoped.map((entry) => {
          const { repo, workspaceName } = entry;
          const open = entry === group;
          return <section className="history-group" key={repo.id}>
            <button className="history-group-toggle" aria-expanded={open} title={repo.path}
              onClick={() => setExpanded(open ? '' : repo.id)}>
              <ChevronRight className="disclosure-chevron" /><FolderGit2 /><span>{repo.name}</span>
              {workspaces.length > 1 && <small>{workspaceName}</small>}
            </button>
            <Presence open={open} variant="fold">
              <HistoryFeed repositories={[entry]} worktrees={worktrees} sessions={sessions} query={search} onOpen={onOpen} />
            </Presence>
          </section>;
        })}
    </div>
  </Dialog>;
}

function HistoryFeed({ repositories, worktrees, sessions, query, showRepository, onOpen }: {
  repositories: HistoryRepository[];
  worktrees: Map<string, string[]> | undefined;
  sessions: Session[];
  query: string;
  showRepository?: boolean;
  onOpen: HistoryDialogProps['onOpen'];
}) {
  const byPath = new Map<string, HistoryRepository>();
  const byId = new Map(repositories.map((entry) => [entry.repo.id, entry]));
  for (const entry of repositories) {
    for (const cwd of [...entry.cwds, ...(worktrees?.get(entry.repo.path) ?? [])]) {
      if (!byPath.has(cwd) || cwd === entry.repo.path) byPath.set(cwd, entry);
    }
  }
  const byThread = new Map(sessions.filter(({ threadId, repoId }) => threadId && byId.has(repoId))
    .map(({ threadId, repoId }) => [threadId!, byId.get(repoId)!]));
  const owner = (thread: HistoryThread) => byThread.get(thread.id) ?? byPath.get(thread.cwd);
  const { page, loading, error, loadMore, retry } = useHistory(worktrees && [...byPath.keys()], query);
  const { detail, detailError, inspect, clearDetail } = useHistoryDetail();
  useEffect(clearDetail, [clearDetail, query]);

  const observeMore = useCallback((button: HTMLButtonElement | null) => {
    if (!button || loading || error) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) loadMore();
    }, { root: button.closest('.history-list'), rootMargin: '0px 0px 80px' });
    observer.observe(button);
    return () => observer.disconnect();
  }, [loading, error, loadMore]);

  return <>
    {page.data.map((thread) => {
      const entry = owner(thread);
      const subtitle = thread.preview !== thread.name && thread.name ? thread.preview : '';
      const selected = detail?.id === thread.id ? detail : null;
      return <div key={thread.id}>
        <div className={'history-row' + (selected ? ' current' : '')}>
          <button className="history-summary" onClick={() => selected ? clearDetail() : inspect(thread)} aria-expanded={!!selected}>
            <History /><span><strong>{thread.name || thread.preview || 'Untitled conversation'}</strong>
              {(showRepository || subtitle) && <small>{[showRepository && (entry?.repo.name ?? thread.cwd), subtitle].filter(Boolean).join(' · ')}</small>}</span>
            <time dateTime={new Date(thread.updatedAt * 1000).toISOString()}>{new Date(thread.updatedAt * 1000).toLocaleDateString()}</time>
          </button>
          {entry && <>
            <button className="icon-button" title="Resume conversation" aria-label="Resume conversation"
              onClick={() => onOpen(entry.repo, entry.workspaceId, thread, false)}><Play /></button>
            <button className="icon-button" title="Fork conversation" aria-label="Fork conversation"
              onClick={() => onOpen(entry.repo, entry.workspaceId, thread, true)}><GitFork /></button>
          </>}
        </div>
        <Presence open={!!selected} variant="fold">
          {selected && <div className="thread-detail">
            <div className="detail-path"><FolderOpen />{selected.cwd}<Clock3 />{new Date(selected.updatedAt * 1000).toLocaleString()}</div>
            <p>{selected.preview}</p>{detailError && <p className="error-text" role="alert">{detailError}</p>}
            {entry && <footer><button onClick={() => onOpen(entry.repo, entry.workspaceId, selected, true)}><GitFork /> Fork</button>
              <button className="primary" onClick={() => onOpen(entry.repo, entry.workspaceId, selected, false)}><Play /> Resume</button></footer>}
          </div>}
        </Presence>
      </div>;
    })}
    {loading && <p className="list-note" role="status">Loading conversations…</p>}
    {!loading && !page.data.length && !error && !page.nextCursor && <p className="list-note">No conversations found.</p>}
    {error && <div className="history-error"><p className="error-text" role="alert">{error}</p><button onClick={retry}>Try again</button></div>}
    {page.nextCursor && !error && <button className="history-more" ref={observeMore} onClick={loadMore} disabled={loading}>Load more</button>}
  </>;
}

