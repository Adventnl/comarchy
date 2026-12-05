import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Clock3, FolderOpen, GitBranch, GitFork, History, Play, Search, X } from 'lucide-react';
import type { HistoryThread, Preferences, Repository, RepositorySettings, Session, Worktree } from './model';
import { fileName } from './model';

export function Dialog({ title, onClose, children, wide = false }: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
}) {
  const target = useRef<HTMLDialogElement>(null);
  useEffect(() => { target.current?.showModal(); }, []);
  return <dialog ref={target} className={'dialog' + (wide ? ' dialog-wide' : '')} aria-label={title}
    onCancel={(event) => { event.preventDefault(); onClose(); }}>
    <header className="dialog-header"><h2>{title}</h2><button className="icon-button" aria-label="Close dialog" onClick={onClose}><X /></button></header>
    <div className="dialog-body">{children}</div>
  </dialog>;
}

export function NameDialog({ title, label, initial = '', onClose, onSave }: {
  title: string; label: string; initial?: string; onClose: () => void; onSave: (value: string) => void;
}) {
  const [name, setName] = useState(initial);
  return <Dialog title={title} onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => { event.preventDefault(); if (name.trim()) onSave(name.trim()); }}>
      <label>{label}<input autoFocus required maxLength={80} value={name} onChange={(event) => setName(event.target.value)} /></label>
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary" type="submit">Save</button></footer>
    </form>
  </Dialog>;
}

const notificationOptions = [
  ['notifyApproval', 'Needs approval'],
  ['notifyInput', 'Needs input'],
  ['notifyFinished', 'Turn finished'],
  ['notifyError', 'Error'],
  ['notifyDisconnected', 'Disconnected'],
] as const;

export function PreferencesDialog({ value, onClose, onSave }: {
  value: Preferences; onClose: () => void; onSave: (value: Preferences) => void;
}) {
  const [settings, set] = useState(value);
  const change = <Key extends keyof Preferences>(key: Key, data: Preferences[Key]) => set((current) => ({ ...current, [key]: data }));
  return <Dialog title="Settings" onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => { event.preventDefault(); onSave(settings); }}>
      <fieldset><legend>Codex</legend>
        <label>Executable path<div className="joined-input">
          <input autoCapitalize="none" autoCorrect="off" spellCheck={false} value={settings.codexPath} placeholder="Auto-detect" onChange={(event) => change('codexPath', event.target.value)} />
          <button type="button" className="icon-button" aria-label="Choose executable" onClick={() => {
            void open({ title: 'Choose the Codex executable' }).then((path) => { if (typeof path === 'string') change('codexPath', path); });
          }}><FolderOpen /></button>
        </div></label>
        <label className="check"><input type="checkbox" checked={settings.structured} onChange={(event) => change('structured', event.target.checked)} /> Structured session status and composer</label>
      </fieldset>
      <fieldset><legend>Terminal</legend>
        <label className="check"><input type="checkbox" checked={settings.optionIsMeta} onChange={(event) => change('optionIsMeta', event.target.checked)} /> Use Option as Meta</label>
        <label>Multiline shortcut <select value={settings.multilineKey} onChange={(event) => change('multilineKey', event.target.value as Preferences['multilineKey'])}>
          <option value="native">Codex keymap</option><option value="shift">Shift + Enter</option><option value="option">Option + Enter</option>
        </select></label>
      </fieldset>
      <fieldset><legend>Notifications</legend><div className="check-grid">{notificationOptions.map(([key, label]) =>
        <label key={key} className="check"><input type="checkbox" checked={settings[key]} onChange={(event) => change(key, event.target.checked)} /> {label}</label>)}</div>
      </fieldset>
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary">Save</button></footer>
    </form>
  </Dialog>;
}

export function RepositoryDialog({ repo, onClose, onSave }: {
  repo: Repository; onClose: () => void; onSave: (settings: RepositorySettings) => void;
}) {
  const initial = repo.settings;
  const [program, setProgram] = useState(initial.setupProgram);
  const [args, setArgs] = useState(initial.setupArgs.join('\n'));
  const [vars, setVars] = useState(Object.entries(initial.environment).map(([key, value]) => key + '=' + value).join('\n'));
  const [files, setFiles] = useState(initial.envFiles.join('\n'));
  const [port, setPort] = useState(initial.port?.toString() ?? '');
  const [error, setError] = useState('');
  return <Dialog title={repo.name + ' settings'} onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => {
      event.preventDefault();
      const environment = Object.create(null) as Record<string, string>;
      for (const line of vars.split('\n').filter(Boolean)) {
        const separator = line.indexOf('=');
        if (separator < 1 || !/^[A-Za-z_][A-Za-z_0-9]*$/.test(line.slice(0, separator).trim())) {
          setError('Enter one NAME=value per line.');
          return;
        }
        environment[line.slice(0, separator).trim()] = line.slice(separator + 1);
      }
      onSave({ setupProgram: program.trim(), setupArgs: args ? args.split('\n') : [], environment,
        envFiles: files.split('\n').map((file) => file.trim()).filter(Boolean), port: port ? Number(port) : null });
    }}>
      <label>Setup executable<input autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder="pnpm" value={program} onChange={(event) => setProgram(event.target.value)} /></label>
      <label>Setup arguments <span className="muted">One argument per line</span><textarea autoCapitalize="none" autoCorrect="off" spellCheck={false} rows={2} placeholder="install" value={args} onChange={(event) => setArgs(event.target.value)} /></label>
      <label>Environment variables<textarea autoCapitalize="none" autoCorrect="off" spellCheck={false} rows={3} placeholder="NAME=value" value={vars} onChange={(event) => setVars(event.target.value)} /></label>
      <label>Permitted environment files <span className="muted">One checkout-relative path per line</span><textarea autoCapitalize="none" autoCorrect="off" spellCheck={false} rows={2} value={files} onChange={(event) => setFiles(event.target.value)} /></label>
      <label>Development port<input type="number" min="1" max="65535" value={port} onChange={(event) => setPort(event.target.value)} /></label>
      {error && <p className="error-text" role="alert">{error}</p>}
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary">Save</button></footer>
    </form>
  </Dialog>;
}

interface HistoryPage { data: HistoryThread[]; nextCursor: string | null }

export function HistoryDialog({ repo, cwds, onClose, onNew, onOpen }: {
  repo: Repository; cwds: string[]; onClose: () => void;
  onNew: () => void; onOpen: (thread: HistoryThread, fork: boolean) => void;
}) {
  const [query, setQuery] = useState('');
  const [page, setPage] = useState<HistoryPage>({ data: [], nextCursor: null });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [detail, setDetail] = useState<HistoryThread | null>(null);
  const [detailError, setDetailError] = useState('');
  const sequence = useRef(0);
  const paths = cwds.join('\0');
  const load = (cursor: string | null, visit: number) => {
    setLoading(true);
    setError('');
    return invoke<HistoryPage>('codex_history', { cwds: paths.split('\0'), search: query.trim() || null, cursor })
      .then((next) => {
        if (visit !== sequence.current) return;
        setPage((previous) => ({ data: cursor ? [...previous.data, ...next.data] : next.data, nextCursor: next.nextCursor }));
      }).catch((reason) => {
        if (visit === sequence.current) setError(String(reason));
      }).finally(() => { if (visit === sequence.current) setLoading(false); });
  };
  useEffect(() => {
    const visit = ++sequence.current;
    setPage({ data: [], nextCursor: null });
    setLoading(true);
    const timer = window.setTimeout(() => { void load(null, visit); }, 175);
    return () => { window.clearTimeout(timer); sequence.current++; };
  }, [paths, query]);

  const inspect = (thread: HistoryThread) => {
    setDetail(thread);
    setDetailError('');
    void invoke<HistoryThread>('codex_inspect', { threadId: thread.id })
      .then((next) => setDetail((current) => current?.id === thread.id ? next : current))
      .catch((reason) => setDetailError(String(reason)));
  };

  return <Dialog title={repo.name + ' history'} onClose={onClose} wide>
    <div className="history-toolbar"><label className="search-box"><Search /><input autoFocus placeholder="Search conversations" value={query}
      onChange={(event) => { setDetail(null); setQuery(event.target.value); }} /></label>
      <button className="text-button" onClick={onNew}><Play /> New conversation</button></div>
    <div className="history-list">
      {page.data.map((thread) => <div className={'history-row' + (detail?.id === thread.id ? ' current' : '')} key={thread.id}>
        <button className="history-summary" onClick={() => inspect(thread)} aria-expanded={detail?.id === thread.id}>
          <History /><span><strong>{thread.name || thread.preview || 'Untitled conversation'}</strong>
            {thread.preview && thread.preview !== thread.name && <small>{thread.preview}</small>}</span>
          <time dateTime={new Date(thread.updatedAt * 1000).toISOString()}>{new Date(thread.updatedAt * 1000).toLocaleDateString()}</time>
        </button>
        <button className="icon-button" title="Resume conversation" aria-label="Resume conversation" onClick={() => onOpen(thread, false)}><Play /></button>
        <button className="icon-button" title="Fork conversation" aria-label="Fork conversation" onClick={() => onOpen(thread, true)}><GitFork /></button>
      </div>)}
      {loading && <p className="list-note">Loading conversations…</p>}
      {!loading && !page.data.length && !error && <p className="list-note">No conversations found.</p>}
      {error && <p className="error-text" role="alert">{error}</p>}
      {page.nextCursor && <button onClick={() => void load(page.nextCursor, sequence.current)} disabled={loading}>Load more</button>}
    </div>
    {detail && <div className="thread-detail"><div className="detail-path"><FolderOpen />{detail.cwd}<Clock3 />{new Date(detail.updatedAt * 1000).toLocaleString()}</div>
      <p>{detail.preview}</p>{detailError && <p className="error-text">{detailError}</p>}
      <footer><button onClick={() => onOpen(detail, true)}><GitFork /> Fork</button><button className="primary" onClick={() => onOpen(detail, false)}><Play /> Resume</button></footer>
    </div>}
  </Dialog>;
}

export function WorktreeDialog({ repo, onClose, onCreated }: {
  repo: Repository; onClose: () => void; onCreated: (path: string) => void;
}) {
  const [branch, setBranch] = useState('');
  const [path, setPath] = useState('');
  const [base, setBase] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  return <Dialog title="Create worktree" onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => {
      event.preventDefault();
      if (busy) return;
      setBusy(true);
      setError('');
      const target = path.trim();
      void invoke('checkout_worktree_create', { cwd: repo.path, path: target, branch: branch.trim(), base: base.trim() || null })
        .then(() => onCreated(target)).catch((reason) => setError(String(reason))).finally(() => setBusy(false));
    }}>
      <label>Branch<input autoFocus autoCapitalize="none" autoCorrect="off" spellCheck={false} value={branch} onChange={(event) => setBranch(event.target.value)} required /></label>
      <label>Worktree path<div className="joined-input"><input autoCapitalize="none" autoCorrect="off" spellCheck={false} value={path} onChange={(event) => setPath(event.target.value)} required />
        <button className="icon-button" type="button" title="Choose worktree path" aria-label="Choose worktree path" onClick={() => {
          void save({ title: 'Choose a new worktree path', defaultPath: repo.path + '-' + (branch.replace(/[^a-zA-Z0-9_-]/g, '-') || 'worktree') })
            .then((chosen) => { if (chosen) setPath(chosen); });
        }}><FolderOpen /></button></div></label>
      <label>Start from<input autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder="HEAD" value={base} onChange={(event) => setBase(event.target.value)} /></label>
      {error && <p className="error-text" role="alert">{error}</p>}
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary" disabled={busy}>{busy ? 'Creating…' : 'Create'}</button></footer>
    </form>
  </Dialog>;
}

export function CheckoutChoices({ root, worktrees, value, onChange }: {
  root: string; worktrees: Worktree[]; value: string; onChange: (path: string) => void;
}) {
  return <label>Checkout<select aria-label="Checkout" value={value} onChange={(event) => onChange(event.target.value)}>
    <option value={root}>{fileName(root)}</option>
    {value !== root && !worktrees.some((tree) => tree.path === value) && <option value={value}>{fileName(value)}</option>}
    {worktrees.filter((tree) => tree.path !== root && !tree.bare).map((tree) =>
      <option key={tree.path} value={tree.path}>{fileName(tree.path)}{tree.branch ? ' · ' + tree.branch : ''}</option>)}
  </select></label>;
}

export function MoveSessionDialog({ repo, worktrees, session, onClose, onSave }: {
  repo: Repository; worktrees: Worktree[]; session: Session; onClose: () => void; onSave: (path: string) => void;
}) {
  const [path, setPath] = useState(session.cwd);
  return <Dialog title={'Change checkout · ' + session.name} onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => { event.preventDefault(); onSave(path); }}>
      <CheckoutChoices root={repo.path} worktrees={worktrees} value={path} onChange={setPath} />
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary" disabled={path === session.cwd}>Move session</button></footer>
    </form>
  </Dialog>;
}

export function NewSessionDialog({ repo, repositories, worktrees, cwd, onSelectRepo, onClose, onSave }: {
  repo: Repository; repositories: Repository[]; worktrees: Worktree[]; cwd: string;
  onSelectRepo: (repo: Repository) => void; onClose: () => void;
  onSave: (name: string, path: string, mode: 'codex' | 'shell') => void;
}) {
  const [name, setName] = useState('');
  const [checkout, setCheckout] = useState<{ repoId: string; path: string }>();
  const path = checkout?.repoId === repo.id ? checkout.path : cwd;
  const [mode, setMode] = useState<'codex' | 'shell'>('codex');
  return <Dialog title="New session" onClose={onClose}>
    <form className="edit-form" onSubmit={(event) => { event.preventDefault(); onSave(name.trim() || fileName(path), path, mode); }}>
      <label>Name<input autoFocus value={name} placeholder={fileName(path)} maxLength={80} onChange={(event) => setName(event.target.value)} /></label>
      <label>Repository<select aria-label="Repository" value={repo.id} onChange={(event) => {
        const selected = repositories.find((item) => item.id === event.target.value);
        if (selected) { setCheckout(undefined); onSelectRepo(selected); }
      }}>
        {repositories.map((item) => <option key={item.id} value={item.id} title={item.path}>{item.name}</option>)}
      </select></label>
      <CheckoutChoices root={repo.path} worktrees={worktrees} value={path} onChange={(path) => setCheckout({ repoId: repo.id, path })} />
      <label>Process<select value={mode} onChange={(event) => setMode(event.target.value as 'codex' | 'shell')}><option value="codex">Codex</option><option value="shell">Shell</option></select></label>
      <footer><button type="button" onClick={onClose}>Cancel</button><button className="primary"><GitBranch /> Open</button></footer>
    </form>
  </Dialog>;
}
