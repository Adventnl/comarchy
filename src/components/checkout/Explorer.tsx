import { ChevronRight, RefreshCw, Search, X } from 'lucide-react';
import { Fragment, useMemo } from 'react';
import { useExplorer } from '../../hooks/useExplorer';
import { useCheckoutTree } from '../../hooks/useCheckoutTree';
import type { Change, FileEntry } from '../../shared/types/checkout';
import { ChangeMark } from './ChangeMark';
import { FilePreview } from './FilePreview';
import { FileIcon } from './FileIcon';
import { Presence } from '../motion/Presence';
import '../../shared/styles/checkout.css';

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
      data-hidden-file={entry.path.split('/').some((part) => part.startsWith('.')) || undefined}
      title={entry.path}
      style={{ paddingInlineStart: 5 + depth * 12 }}
      aria-expanded={entry.directory ? expanded : undefined}
      aria-pressed={entry.directory ? undefined : selected}
      onClick={() => entry.directory ? options.toggle(entry.path) : options.open(entry.path)}
    >
      <span className="checkout-chevron" aria-hidden="true">{entry.directory && <ChevronRight className="disclosure-chevron" />}</span>
      <FileIcon entry={entry} expanded={expanded} />
      <span className="checkout-file-name">{entry.name}</span>
      {search && entry.path !== entry.name && <span className="checkout-path">{entry.path.slice(0, -entry.name.length - 1)}</span>}
      <ChangeMark change={options.changes.get(entry.path)} />
    </button>
    {entry.directory && expanded && <div className="explorer-children">
      <TreeBranch directory={entry.path} depth={depth + 1} options={options} />
    </div>}
  </Fragment>;
}

function TreeBranch({ directory, depth, options }: { directory: string; depth: number; options: TreeOptions }) {
  const { cwd, showHidden, showIgnored, revision } = options;
  const { result, error } = useCheckoutTree(cwd, directory, showHidden, showIgnored, revision);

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

  if (!result) return <div className="checkout-note explorer-loading" role="status"
    style={{ paddingInlineStart: 17 + depth * 12 }}>Loading…</div>;

  return <>
    {result.entries.map((entry) => <TreeRow key={entry.path} entry={entry} depth={depth} options={options} />)}
    {missing.map((entry) => entry.directory
      ? <div key={entry.path} className="checkout-note" title={entry.path}>{entry.path} · deleted</div>
      : <TreeRow key={entry.path} entry={entry} depth={depth} options={options} />)}
    {result?.truncated && <div className="checkout-note">More entries available through filename search</div>}
    {result && result.entries.length === 0 && missing.length === 0 && <div className="checkout-note">No files</div>}
  </>;
}

export function Explorer({ cwd }: { cwd: string }) {
  const { options, refresh, error, showHidden, setHidden, showIgnored, setIgnored, selected, setSelected, preview, setPreview,
    query, setQuery, key, searchResult, setSearchResult, treeError, setTreeError, previewError, reveal } = useExplorer(cwd);

  return <div className="checkout-view">
    <div className="checkout-toolbar">
      <label className="checkout-search">
        <Search />
        <input aria-label="Find files by name" placeholder="Find file…" value={query} onChange={(event) => {
          setQuery(event.target.value);
          setSearchResult(undefined);
          setTreeError('');
        }} />
      </label>
      <button type="button" aria-pressed={showHidden} title="Toggle hidden files" onClick={() => setHidden(!showHidden)}>Hidden</button>
      <button type="button" aria-pressed={showIgnored} title="Show Git-ignored files" onClick={() => setIgnored(!showIgnored)}>Ignored</button>
      <button type="button" className="icon-button" title="Refresh files" aria-label="Refresh files" onClick={refresh}><RefreshCw /></button>
    </div>
    {error && <div className="checkout-note checkout-failure" role="alert">{error}</div>}
    <div className={'checkout-split' + (selected ? ' checkout-has-detail' : '')}>
      <div className="checkout-list" aria-label={key ? 'File results' : 'Files'}>
        {key ? <>
          {treeError && <div className="checkout-note" role="alert">{treeError}</div>}
          {searchResult?.entries.map((entry) => <TreeRow entry={entry} depth={0} key={entry.path} options={options} search />)}
          {searchResult?.entries.length === 0 && <div className="checkout-note">No matching files</div>}
          {searchResult?.truncated && <div className="checkout-note">Refine the search to see more files</div>}
        </> : <TreeBranch directory="" depth={0} options={options} />}
      </div>
      <Presence open={!!selected} variant="pane" className="checkout-detail-pane">
        {selected && <section className="checkout-detail" aria-label={selected}>
          <div className="checkout-detail-header">
            <span title={selected}>{selected}</span>
            <button type="button" onClick={() => void reveal(selected)}>Reveal</button>
            <button type="button" className="icon-button" title="Close preview" aria-label="Close preview" onClick={() => { setSelected(null); setPreview(undefined); }}><X /></button>
          </div>
          {previewError && selected && <div className="checkout-note" role="status">{previewError}</div>}
          {preview?.path === selected
            ? <div className="checkout-preview-content motion-reveal" key={selected}><FilePreview preview={preview} /></div>
            : <div className="checkout-note" role="status">Loading preview…</div>}
        </section>}
      </Presence>
    </div>
  </div>;
}

