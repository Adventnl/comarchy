import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ask } from '@tauri-apps/plugin-dialog';
import {
  ArrowDown, ArrowUp, ChevronDown, ChevronRight, File, FileCode2, FileImage, FileJson,
  FileText, Folder, FolderOpen, GitBranch, Link2, Minus, Plus, RefreshCw, Search, X,
} from 'lucide-react';
import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import './checkout.css';

interface Change {
  path: string;
  oldPath: string | null;
  staged: string | null;
  unstaged: string | null;
  conflict: boolean;
  untracked: boolean;
}

interface CheckoutStatus {
  branch: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  locked: boolean;
  unborn: boolean;
  changes: Change[];
  truncated: boolean;
}

interface FileEntry {
  name: string;
  path: string;
  directory: boolean;
  symlink: boolean;
}

interface TreeReply {
  entries: FileEntry[];
  truncated: boolean;
}

interface TextReply {
  text: string;
  truncated: boolean;
}

type GitAction =
  | { kind: 'stage' | 'unstage'; path: string; oldPath: string | null }
  | { kind: 'stageAll' | 'unstageAll' | 'fetch' | 'push' | 'history' | 'branches' }
  | { kind: 'pull' | 'stashPop'; confirmed: true }
  | { kind: 'stash'; message: string; confirmed: true }
  | { kind: 'discard'; path: string; untracked: boolean; confirmed: true }
  | { kind: 'diff'; path: string; oldPath: string | null; staged: boolean; untracked: boolean }
  | { kind: 'commit'; message: string }
  | { kind: 'createBranch' | 'compare'; branch: string }
  | { kind: 'switchBranch'; branch: string; confirmed: true };

interface Subscription {
  callbacks: Set<() => void>;
  close: Promise<() => void>;
}

const subscriptions = new Map<string, Subscription>();

export function watchCheckout(cwd: string, refresh: () => void) {
  let subscription = subscriptions.get(cwd);
  if (!subscription) {
    const callbacks = new Set<() => void>();
    const close = (async () => {
      let watched: string | undefined;
      const unlisten = await listen<string>('checkout-changed', ({ payload }) => {
        if (payload === watched) callbacks.forEach((callback) => callback());
      });
      try {
        watched = await invoke<string>('checkout_watch', { cwd });
      } catch {
        unlisten();
        return () => {};
      }
      return () => {
        unlisten();
        void invoke('checkout_unwatch', { cwd: watched }).catch(() => {});
      };
    })().catch(() => () => {});
    subscription = { callbacks, close };
    subscriptions.set(cwd, subscription);
  }
  const active = subscription;
  active.callbacks.add(refresh);
  return () => {
    active.callbacks.delete(refresh);
    if (active.callbacks.size === 0 && subscriptions.get(cwd) === active) {
      subscriptions.delete(cwd);
      void active.close.then((close) => close());
    }
  };
}

function useCheckout(cwd: string) {
  const [snapshot, setSnapshot] = useState<CheckoutStatus>();
  const [error, setError] = useState('');
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision((current) => current + 1), []);
  useEffect(() => watchCheckout(cwd, refresh), [cwd, refresh]);
  useEffect(() => {
    let current = true;
    void invoke<CheckoutStatus>('checkout_status', { cwd }).then((status) => {
      if (!current) return;
      setSnapshot(status);
      setError('');
    }).catch((reason) => { if (current) setError(String(reason)); });
    return () => { current = false; };
  }, [cwd, revision]);
  return { snapshot, error, refresh, revision };
}

function basename(path: string) {
  return path.slice(path.lastIndexOf('/') + 1);
}

function extension(path: string) {
  const name = basename(path).toLowerCase();
  return name.includes('.') ? name.slice(name.lastIndexOf('.') + 1) : name;
}

const sourceExtensions = new Set(['c', 'cpp', 'cs', 'css', 'go', 'h', 'hpp', 'html', 'java', 'js', 'jsx', 'kt', 'lua', 'mjs', 'php', 'py', 'rb', 'rs', 'sh', 'sql', 'swift', 'ts', 'tsx', 'xml', 'zsh']);
const dataExtensions = new Set(['json', 'jsonc', 'toml', 'yaml', 'yml']);
const imageExtensions = new Set(['avif', 'gif', 'ico', 'jpeg', 'jpg', 'png', 'svg', 'webp']);
const keyword = /^(as|async|await|break|case|catch|class|const|continue|def|else|enum|export|false|fn|for|from|function|if|impl|import|in|interface|let|match|mod|mut|new|nil|none|null|pub|return|self|static|struct|super|switch|this|throw|trait|true|try|type|use|var|while|yield)$/i;
const tokenPattern = /("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\/\/.*|#.*|\b\d[\d._]*\b|\b[A-Za-z_$][\w$]*\b)/g;
const lineLimit = 1800;

function FileIcon({ entry, expanded = false }: { entry: FileEntry; expanded?: boolean }) {
  if (entry.directory) return expanded ? <FolderOpen /> : <Folder />;
  if (entry.symlink) return <Link2 />;
  const ext = extension(entry.name);
  if (sourceExtensions.has(ext)) return <FileCode2 />;
  if (dataExtensions.has(ext)) return <FileJson />;
  if (imageExtensions.has(ext)) return <FileImage />;
  if (['md', 'txt', 'readme', 'license'].includes(ext)) return <FileText />;
  return <File />;
}

const codeDescriptions: Record<string, string> = {
  A: 'added', C: 'copied', D: 'deleted', M: 'modified', R: 'renamed', T: 'type changed', U: 'conflicted', '?': 'untracked',
};

function ChangeMark({ change }: { change?: Change }) {
  if (!change) return null;
  if (change.conflict) return <span className="checkout-mark marked-conflict" title="Merge conflict">U</span>;
  if (change.untracked) return <span className="checkout-mark marked-untracked" title="Untracked">?</span>;
  return <span className="checkout-marks">
    {change.staged && <span className="checkout-mark marked-staged" title={`Staged · ${codeDescriptions[change.staged] ?? change.staged}`}>{change.staged}</span>}
    {change.unstaged && <span className="checkout-mark marked-unstaged" title={`Unstaged · ${codeDescriptions[change.unstaged] ?? change.unstaged}`}>{change.unstaged}</span>}
  </span>;
}

function HighlightedLine({ line }: { line: string }) {
  return <>{line.split(tokenPattern).map((part, index) => {
    if (index % 2 === 0) return part;
    const kind = part.startsWith('//') || part.startsWith('#') ? 'comment'
      : ['"', "'", '`'].includes(part[0] ?? '') ? 'string'
      : /^\d/.test(part) ? 'number'
      : keyword.test(part) ? 'keyword' : '';
    return kind ? <span key={index} className={'syntax-' + kind}>{part}</span> : part;
  })}</>;
}

function CodeView({ reply, diff = false, filename }: { reply: TextReply; diff?: boolean; filename?: string }) {
  const lines = useMemo(() => reply.text.split(/\r?\n/, lineLimit + 1), [reply.text]);
  const language = extension(filename ?? '');
  const highlighted = sourceExtensions.has(language) || dataExtensions.has(language);
  return <div className="checkout-code" tabIndex={0}>
    {lines.slice(0, lineLimit).map((line, index) => {
      const kind = diff ? line.startsWith('+++') || line.startsWith('---') || line.startsWith('diff ') ? ' diff-header'
        : line.startsWith('+') ? ' diff-add'
        : line.startsWith('-') ? ' diff-delete'
        : line.startsWith('@@') ? ' diff-hunk' : '' : '';
      return <div className={'checkout-line' + kind} key={index}>
        {!diff && <span className="checkout-line-number" aria-hidden="true">{index + 1}</span>}
        <code>{!diff && highlighted ? <HighlightedLine line={line} /> : line || ' '}</code>
      </div>;
    })}
    {(reply.truncated || lines.length > lineLimit) && <div className="checkout-note">Preview limit reached</div>}
  </div>;
}

interface TreeOptions {
  cwd: string;
  showHidden: boolean;
  showIgnored: boolean;
  revision: number;
  selected: string | null;
  folders: Set<string>;
  changes: Map<string, Change>;
  toggle: (directory: string) => void;
  open: (path: string) => void;
}

function TreeRow({ entry, depth, options, search = false }: { entry: FileEntry; depth: number; options: TreeOptions; search?: boolean }) {
  const expanded = options.folders.has(entry.path);
  const selected = options.selected === entry.path;
  return <Fragment>
    <button
      type="button"
      className={'checkout-file' + (selected ? ' selected' : '')}
      title={entry.path}
      style={{ paddingInlineStart: 5 + depth * 12 }}
      aria-expanded={entry.directory ? expanded : undefined}
      aria-pressed={entry.directory ? undefined : selected}
      onClick={() => entry.directory ? options.toggle(entry.path) : options.open(entry.path)}
    >
      <span className="checkout-chevron">{entry.directory && (expanded ? <ChevronDown /> : <ChevronRight />)}</span>
      <FileIcon entry={entry} expanded={expanded} />
      <span className="checkout-file-name">{entry.name}</span>
      {search && entry.path !== entry.name && <span className="checkout-path">{entry.path.slice(0, -entry.name.length - 1)}</span>}
      <ChangeMark change={options.changes.get(entry.path)} />
    </button>
    {entry.directory && expanded && <TreeBranch directory={entry.path} depth={depth + 1} options={options} />}
  </Fragment>;
}

function TreeBranch({ directory, depth, options }: { directory: string; depth: number; options: TreeOptions }) {
  const [result, setResult] = useState<TreeReply>();
  const [error, setError] = useState('');
  const { cwd, showHidden, showIgnored, revision } = options;

  useEffect(() => {
    let current = true;
    void invoke<TreeReply>('checkout_tree', { cwd, directory, showHidden, showIgnored })
      .then((data) => { if (current) { setResult(data); setError(''); } })
      .catch((reason) => { if (current) setError(String(reason)); });
    return () => { current = false; };
  }, [cwd, directory, showHidden, showIgnored, revision]);

  const missing = useMemo(() => {
    if (!result || result.truncated) return [];
    const prefix = directory ? directory + '/' : '';
    const seen = new Set(result.entries.map((entry) => entry.name));
    const entries: FileEntry[] = [];
    for (const [path, change] of options.changes) {
      if (!path.startsWith(prefix) || (change.staged !== 'D' && change.unstaged !== 'D' && path !== change.oldPath)) continue;
      const [name, child] = path.slice(prefix.length).split('/', 2);
      if (!name || seen.has(name) || (!showHidden && name.startsWith('.'))) continue;
      seen.add(name);
      entries.push({ name, path: prefix + name, directory: !!child, symlink: false });
    }
    return entries.sort((left, right) => left.name.localeCompare(right.name));
  }, [result, directory, options.changes, showHidden]);

  if (error) {
    return <div className="checkout-note" role="status">{error}</div>;
  }

  return <>
    {result?.entries.map((entry) => <TreeRow key={entry.path} entry={entry} depth={depth} options={options} />)}
    {missing.map((entry) => entry.directory
      ? <div key={entry.path} className="checkout-note" title={entry.path}>{entry.path} · deleted</div>
      : <TreeRow key={entry.path} entry={entry} depth={depth} options={options} />)}
    {result?.truncated && <div className="checkout-note">More entries available through filename search</div>}
    {result && result.entries.length === 0 && missing.length === 0 && <div className="checkout-note">No files</div>}
  </>;
}

export function Explorer({ cwd }: { cwd: string }) {
  const { snapshot, refresh, revision } = useCheckout(cwd);
  const [showHidden, setHidden] = useState(false);
  const [showIgnored, setIgnored] = useState(false);
  const [folders, setFolders] = useState(new Set<string>());
  const [selected, setSelected] = useState<string | null>(null);
  const [preview, setPreview] = useState<(TextReply & { path: string })>();
  const [query, setQuery] = useState('');
  const [searchResult, setSearchResult] = useState<TreeReply>();
  const [treeError, setTreeError] = useState('');
  const [previewError, setPreviewError] = useState('');
  const key = query.trim();
  const changes = useMemo(() => {
    const map = new Map<string, Change>();
    for (const change of snapshot?.changes ?? []) {
      map.set(change.path, change);
      if (change.oldPath) map.set(change.oldPath, { ...change, staged: 'D', unstaged: null });
    }
    return map;
  }, [snapshot]);

  useEffect(() => {
    if (!key) return;
    let current = true;
    const timer = window.setTimeout(() => {
      void invoke<TreeReply>('checkout_search', { cwd, query: key, showHidden, showIgnored }).then((result) => {
        if (current) { setSearchResult(result); setTreeError(''); }
      }).catch((reason) => { if (current) setTreeError(String(reason)); });
    }, 180);
    return () => { current = false; window.clearTimeout(timer); };
  }, [cwd, key, revision, showHidden, showIgnored]);

  useEffect(() => {
    if (!selected) return;
    let current = true;
    void invoke<TextReply>('checkout_preview', { cwd, path: selected }).then((data) => {
      if (current) { setPreview({ ...data, path: selected }); setPreviewError(''); }
    }).catch((reason) => { if (current) { setPreview(undefined); setPreviewError(String(reason)); } });
    return () => { current = false; };
  }, [cwd, selected, revision]);

  const options: TreeOptions = {
    cwd, showHidden, showIgnored, revision, selected, folders, changes,
    open: (path) => { setSelected(path); setPreviewError(''); },
    toggle: (path) => setFolders((previous) => {
      const next = new Set(previous);
      if (!next.delete(path)) next.add(path);
      return next;
    }),
  };

  return <div className="checkout-view" role="tabpanel" aria-label="Explorer">
    <div className="checkout-toolbar">
      <label className="checkout-search">
        <Search />
        <input aria-label="Find files by name" placeholder="Find file…" value={query} onChange={(event) => {
          setQuery(event.target.value);
          setSearchResult(undefined);
          setTreeError('');
        }} />
      </label>
      <button type="button" aria-pressed={showHidden} title="Show hidden files" onClick={() => setHidden(!showHidden)}>Hidden</button>
      <button type="button" aria-pressed={showIgnored} title="Show Git-ignored files" onClick={() => setIgnored(!showIgnored)}>Ignored</button>
      <button type="button" className="icon-button" title="Refresh files" aria-label="Refresh files" onClick={refresh}><RefreshCw /></button>
    </div>
    <div className={'checkout-split' + (selected ? ' checkout-has-detail' : '')}>
      <div className="checkout-list" aria-label={key ? 'File results' : 'Files'}>
        {key ? <>
          {treeError && <div className="checkout-note" role="alert">{treeError}</div>}
          {searchResult?.entries.map((entry) => <TreeRow entry={entry} depth={0} key={entry.path} options={options} search />)}
          {searchResult?.entries.length === 0 && <div className="checkout-note">No matching files</div>}
          {searchResult?.truncated && <div className="checkout-note">Refine the search to see more files</div>}
        </> : <TreeBranch directory="" depth={0} options={options} />}
      </div>
      {selected && <section className="checkout-detail" aria-label={selected}>
        <div className="checkout-detail-header">
          <span title={selected}>{selected}</span>
          <button type="button" onClick={() => {
            void invoke('checkout_reveal', { cwd, path: selected }).catch((reason) => setPreviewError(String(reason)));
          }}>Reveal</button>
          <button type="button" className="icon-button" title="Close preview" aria-label="Close preview" onClick={() => { setSelected(null); setPreview(undefined); }}><X /></button>
        </div>
        {previewError && <div className="checkout-note" role="status">{previewError}</div>}
        {preview?.path === selected && <CodeView reply={preview} filename={selected} />}
      </section>}
    </div>
  </div>;
}

interface Detail {
  title: string;
  reply: TextReply;
  diff: boolean;
}

const groups = [
  { name: 'Staged', filter: (file: Change) => !!file.staged && !file.conflict, staged: true },
  { name: 'Changes', filter: (file: Change) => !!file.unstaged && !file.conflict, staged: false },
  { name: 'Untracked', filter: (file: Change) => file.untracked, staged: false },
  { name: 'Conflicts', filter: (file: Change) => file.conflict, staged: false },
];

export function SourceControl({ cwd }: { cwd: string }) {
  const { snapshot, refresh, error: statusError, revision } = useCheckout(cwd);
  const [message, setMessage] = useState('');
  const [feedback, setFeedback] = useState('');
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);
  const [detail, setDetail] = useState<Detail>();
  const [branches, setBranches] = useState<string[]>([]);
  const [branch, setBranch] = useState('');
  const [newBranch, setNewBranch] = useState('');
  const [mode, setMode] = useState<'createBranch' | 'switchBranch' | 'compare'>();
  const actionLock = useRef(false);
  const locked = busy || !!snapshot?.locked;

  const run = async (action: GitAction, result?: { title: string; diff: boolean }) => {
    if (actionLock.current) return false;
    actionLock.current = true;
    setBusy(true);
    setFailure('');
    setFeedback('');
    try {
      const output = await invoke<TextReply>('checkout_git', { cwd, action });
      if (result) {
        setDetail({ ...result, reply: { ...output, text: output.text || 'No changes.' } });
      } else {
        const messages: Partial<Record<GitAction['kind'], string>> = {
          commit: 'Committed', fetch: 'Fetched', push: 'Pushed', pull: 'Pulled', createBranch: 'Branch created',
          switchBranch: 'Branch switched', stash: 'Changes stashed', stashPop: 'Stash restored',
        };
        setFeedback(messages[action.kind] ?? '');
        refresh();
      }
      return true;
    } catch (reason) {
      setFailure(String(reason));
      refresh();
      return false;
    } finally {
      actionLock.current = false;
      setBusy(false);
    }
  };

  useEffect(() => {
    if (mode !== 'switchBranch' && mode !== 'compare') return;
    let current = true;
    void invoke<TextReply>('checkout_git', { cwd, action: { kind: 'branches' } }).then(({ text }) => {
      if (current) setBranches(text.trim().split('\n').filter(Boolean));
    }).catch((reason) => { if (current) setFailure(String(reason)); });
    return () => { current = false; };
  }, [cwd, mode, revision]);

  const confirm = async (question: string, label: string) => {
    try {
      return await ask(question, { title: label, kind: 'warning', okLabel: label, cancelLabel: 'Cancel' });
    } catch (reason) {
      setFailure(String(reason));
      return false;
    }
  };

  const menu = (value: string) => {
    setMode(undefined);
    if (value === 'createBranch' || value === 'switchBranch' || value === 'compare') {
      setBranch('');
      setMode(value);
    } else if (value === 'history') {
      void run({ kind: 'history' }, { title: 'Commit history', diff: false });
    } else if (value === 'stageAll' || value === 'unstageAll') {
      void run({ kind: value });
    } else if (value === 'stash' || value === 'stashPop') {
      const isPop = value === 'stashPop';
      void confirm(isPop ? 'Apply the latest stash to this checkout?' : 'Move tracked and untracked changes into a new stash?', isPop ? 'Apply stash' : 'Stash changes').then((approved) => {
        if (approved) void run(isPop ? { kind: 'stashPop', confirmed: true } : { kind: 'stash', message: '', confirmed: true });
      });
    }
  };

  return <div className="checkout-view" role="tabpanel" aria-label="Source Control" aria-busy={busy}>
    <div className="checkout-toolbar">
      <span className="checkout-branch" title={snapshot?.upstream ?? undefined}><GitBranch /> <span>{snapshot?.branch ?? (snapshot?.detached ? 'Detached HEAD' : 'Branch')}</span></span>
      <span className="checkout-tracking" title={snapshot?.upstream ? `Ahead ${snapshot.ahead}, behind ${snapshot.behind} of ${snapshot.upstream}` : 'No upstream'}>
        {snapshot?.upstream && <><ArrowUp />{snapshot.ahead}<ArrowDown />{snapshot.behind}</>}
      </span>
      <button type="button" disabled={locked} onClick={() => void run({ kind: 'fetch' })}>Fetch</button>
      <button type="button" disabled={locked} onClick={() => {
        void confirm('Fast-forward this checkout from its upstream branch?', 'Pull').then((approved) => {
          if (approved) void run({ kind: 'pull', confirmed: true });
        });
      }}>Pull</button>
      <button type="button" disabled={locked} onClick={() => void run({ kind: 'push' })}>Push</button>
      <button type="button" className="icon-button" title="Refresh Git status" aria-label="Refresh Git status" onClick={refresh}><RefreshCw /></button>
    </div>
    <form className="checkout-toolbar checkout-form" onSubmit={(event) => {
      event.preventDefault();
      if (!message.trim() || locked) return;
      void run({ kind: 'commit', message }).then((success) => { if (success) setMessage(''); });
    }}>
      <input aria-label="Commit message" placeholder="Commit message" value={message} onChange={(event) => setMessage(event.target.value)} />
      <button type="submit" disabled={locked || !message.trim() || !snapshot?.changes.some((file) => file.staged && !file.conflict)}>Commit</button>
      <select aria-label="Git actions" value="" onChange={(event) => menu(event.target.value)}>
        <option value="" disabled>Actions</option>
        <option value="stageAll" disabled={locked}>Stage all</option>
        <option value="unstageAll" disabled={locked}>Unstage all</option>
        <option value="createBranch" disabled={locked}>Create branch</option>
        <option value="switchBranch" disabled={locked}>Switch branch</option>
        <option value="compare">Compare branches</option>
        <option value="stash" disabled={locked}>Stash changes</option>
        <option value="stashPop" disabled={locked}>Apply latest stash</option>
        <option value="history">Commit history</option>
      </select>
    </form>
    {mode && <form className="checkout-toolbar checkout-form" onSubmit={(event) => {
      event.preventDefault();
      if (mode === 'createBranch' && newBranch.trim()) {
        void run({ kind: 'createBranch', branch: newBranch.trim() }).then((success) => {
          if (success) { setMode(undefined); setNewBranch(''); }
        });
      } else if (mode === 'switchBranch' && branch) {
        void confirm(`Switch this checkout to ${branch}?`, 'Switch branch').then((approved) => {
          if (approved) void run({ kind: 'switchBranch', branch, confirmed: true }).then((success) => {
            if (success) setMode(undefined);
          });
        });
      } else if (mode === 'compare' && branch) {
        void run({ kind: 'compare', branch }, { title: `Changes from the merge base to ${branch}`, diff: true });
      }
    }}>
      {mode === 'createBranch'
        ? <input aria-label="New branch name" autoCapitalize="none" autoCorrect="off" spellCheck={false}
            placeholder="New branch name" value={newBranch} onChange={(event) => setNewBranch(event.target.value)} />
        : <select className="checkout-branch-select" aria-label="Target branch" value={branch} onChange={(event) => setBranch(event.target.value)}>
            <option value="" disabled>Select branch</option>
            {branches.filter((name) => name !== snapshot?.branch).map((name) => <option key={name}>{name}</option>)}
          </select>}
      <button type="submit" disabled={mode === 'createBranch' ? locked || !newBranch.trim() : !branch || (locked && mode === 'switchBranch')}>
        {mode === 'createBranch' ? 'Create' : mode === 'switchBranch' ? 'Switch' : 'Compare'}
      </button>
      <button type="button" className="icon-button" title="Cancel branch action" aria-label="Cancel branch action" onClick={() => setMode(undefined)}><X /></button>
    </form>}
    {snapshot?.locked && <div className="checkout-note" role="status">Git is using an index lock. Wait for it to finish.</div>}
    {(failure || statusError) && <div className="checkout-note checkout-failure" role="alert">{failure || statusError}</div>}
    {feedback && <div className="checkout-note" role="status">{feedback}</div>}
    <div className={'checkout-split' + (detail ? ' checkout-has-detail' : '')}>
      <div className="checkout-list" aria-label="Changed files">
        {snapshot?.changes.length === 0 && <div className="checkout-note">Working tree clean</div>}
        {snapshot?.truncated && <div className="checkout-note">Too many changes to show all paths</div>}
        {groups.map(({ name, filter, staged }) => {
          const files = snapshot?.changes.filter(filter);
          if (!files?.length) return null;
          return <section key={name} aria-label={name}>
            <h4 className="checkout-section">{name} <span>{files.length}</span></h4>
            {files.map((file) => <div key={file.path} className="checkout-change">
              <button type="button" className="checkout-file" title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
                onClick={() => void run({ kind: 'diff', path: file.path, oldPath: file.oldPath, staged, untracked: file.untracked },
                  { title: (staged ? 'Staged · ' : '') + file.path, diff: true })}>
                <FileIcon entry={{ name: file.path, path: file.path, directory: false, symlink: false }} />
                <span className="checkout-file-name">{basename(file.path)}</span>
                {file.path.includes('/') && <span className="checkout-path">{file.path.slice(0, file.path.lastIndexOf('/'))}</span>}
                <ChangeMark change={file} />
              </button>
              {!staged && !file.conflict && <button type="button" className="icon-button" disabled={locked}
                title={file.untracked ? 'Discard file' : 'Restore file'}
                aria-label={(file.untracked ? 'Discard ' : 'Restore ') + file.path}
                onClick={() => void confirm(file.untracked ? `Permanently delete ${file.path}?` : `Discard unstaged changes to ${file.path}?`, file.untracked ? 'Delete file' : 'Restore file').then((approved) => {
                  if (approved) void run({ kind: 'discard', path: file.path, untracked: file.untracked, confirmed: true });
                })}><X /></button>}
              <button type="button" className="icon-button" disabled={locked} title={staged ? 'Unstage' : file.conflict ? 'Stage resolution' : 'Stage'}
                aria-label={(staged ? 'Unstage ' : 'Stage ') + file.path}
                onClick={() => void run({ kind: staged ? 'unstage' : 'stage', path: file.path, oldPath: file.oldPath })}>{staged ? <Minus /> : <Plus />}</button>
            </div>)}
          </section>;
        })}
      </div>
      {detail && <section className="checkout-detail" aria-label={detail.title}>
        <div className="checkout-detail-header">
          <span title={detail.title}>{detail.title}</span>
          <button type="button" className="icon-button" title="Close details" aria-label="Close details" onClick={() => setDetail(undefined)}><X /></button>
        </div>
        <CodeView reply={detail.reply} diff={detail.diff} />
      </section>}
    </div>
  </div>;
}
