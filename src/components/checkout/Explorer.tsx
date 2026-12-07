import { ChevronRight, ClipboardPaste, Copy, FilePlus2, FolderOpen, FolderPlus, RefreshCw, Search, X } from 'lucide-react';
import { Fragment, lazy, Suspense, useMemo, useRef, useState } from 'react';
import { parentPath, useExplorer } from '../../hooks/useExplorer';
import { useCheckoutTree } from '../../hooks/useCheckoutTree';
import { useExplorerDrafts } from '../../hooks/useExplorerDrafts';
import { useExplorerDrop } from '../../hooks/useExplorerDrop';
import { fileExtension } from '../../shared/utils/files';
import type { FileEntry } from '../../shared/types/checkout';
import { ChangeMark } from './ChangeMark';
import { FilePreview } from './FilePreview';
import { FileIcon } from './FileIcon';
import { Presence } from '../motion/Presence';
import '../../shared/styles/checkout.css';

const TextEditor = lazy(() => import('./TextEditor'));

type TreeOptions = ReturnType<typeof useExplorer>['options'] & {
  dropTarget: string | null;
  drafts: ReadonlyMap<string, unknown>;
};

function TreeRow({ entry, depth, options, search = false }: { entry: FileEntry; depth: number; options: TreeOptions; search?: boolean }) {
  const expanded = options.folders.has(entry.path);
  const selected = options.entry?.path === entry.path;
  const unpublished = options.decorations.unpublished.has(entry.path);
  const changed = entry.directory && options.decorations.folders.has(entry.path);
  const dirty = options.drafts.has(entry.path);
  const description = [entry.path, dirty ? 'Unsaved edits' : '', unpublished ? 'Unpushed commits' : '',
    changed ? 'Contains local Git changes' : ''].filter(Boolean).join(' · ');
  return <Fragment>
    <button
      type="button"
      className={'checkout-file' + (selected ? ' selected' : '')}
      data-hidden-file={entry.path.split('/').some((part) => part.startsWith('.')) || undefined}
      title={description}
      data-drop-directory={entry.directory ? entry.path : parentPath(entry.path)}
      data-drop-target={entry.directory && options.dropTarget === entry.path || undefined}
      data-local-change={changed || unpublished || undefined}
      style={{ paddingInlineStart: 5 + depth * 12 }}
      aria-expanded={entry.directory ? expanded : undefined}
      aria-current={selected || undefined}
      onClick={() => entry.directory ? options.toggle(entry.path) : options.open(entry.path)}
    >
      <span className="checkout-chevron" aria-hidden="true">{entry.directory && <ChevronRight className="disclosure-chevron" />}</span>
      <FileIcon entry={entry} expanded={expanded} />
      <span className="checkout-file-name">{entry.name}</span>
      {search && entry.path !== entry.name && <span className="checkout-path">{entry.path.slice(0, -entry.name.length - 1)}</span>}
      {changed && <span className="explorer-local-dot" aria-label="Contains local Git changes" />}
      {dirty && <span className="explorer-unsaved" aria-label="Unsaved edits" />}
      {unpublished && <span className="explorer-unpushed" aria-label="Unpushed commits">↑</span>}
      <ChangeMark change={options.changes.get(entry.path)} />
    </button>
    {entry.directory && expanded && <div className="explorer-children">
      <TreeBranch directory={entry.path} depth={depth + 1} options={options} />
    </div>}
  </Fragment>;
}

function TreeBranch({ directory, depth, options }: { directory: string; depth: number; options: TreeOptions }) {
  const { cwd, showHidden, showIgnored, revision, plain } = options;
  const { result, error } = useCheckoutTree(cwd, directory, showHidden, showIgnored, revision, plain);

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
      ? <div key={entry.path} className="checkout-note explorer-deleted" title={entry.path}>{entry.path} · deleted</div>
      : <TreeRow key={entry.path} entry={entry} depth={depth} options={options} />)}
    {result?.truncated && <div className="checkout-note">More entries available through filename search</div>}
    {result && result.entries.length === 0 && missing.length === 0 && <div className="checkout-note">No files</div>}
  </>;
}

export function Explorer({ cwd, plain, visible }: { cwd: string; plain: boolean; visible: boolean }) {
  const { options, refresh, error, showHidden, setHidden, showIgnored, setIgnored, selected, setSelected, preview, setPreview,
    query, setQuery, key, searchResult, setSearchResult, treeError, setTreeError, previewError, reveal, actionError, setActionError,
    busy, directory, setEntry, importEntries, createEntry, copyEntry } = useExplorer(cwd, plain);
  const list = useRef<HTMLDivElement>(null);
  const dropTarget = useExplorerDrop(list, visible, importEntries, setActionError);
  const edits = useExplorerDrafts(cwd, plain, refresh);
  const [create, setCreate] = useState<{ folder: boolean; directory: string }>();
  const [name, setName] = useState('');
  const [mode, setMode] = useState<{ path: string; preview: boolean }>();
  const current = preview?.path === selected ? preview : undefined;
  const draft = selected ? edits.drafts.get(selected) : undefined;
  const saveError = selected ? edits.errors.get(selected) : undefined;
  const text = current?.kind === 'text' && current.data.editable ? current.data.text : undefined;
  const markdown = ['md', 'markdown', 'mdx'].includes(fileExtension(selected ?? ''));
  const canEdit = draft !== undefined || text !== undefined;
  const editing = canEdit && (mode?.path === selected ? !mode?.preview : !markdown);
  const target = directory || 'root';

  function startCreate(folder: boolean) {
    setName('');
    setActionError('');
    setCreate({ folder, directory });
  }

  function save() {
    if (!selected) return;
    void edits.save(selected, (saved) => {
      setPreview((previous) => previous?.path === selected && previous.kind === 'text'
        ? { ...previous, data: { ...previous.data, text: saved } }
        : previous);
    });
  }

  const treeOptions = { ...options, dropTarget, drafts: edits.drafts };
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
      {!plain && <button type="button" aria-pressed={showIgnored} title="Show Git-ignored files" onClick={() => setIgnored(!showIgnored)}>Ignored</button>}
      <button type="button" className="icon-button" title="Refresh files" aria-label="Refresh files" onClick={refresh}><RefreshCw /></button>
    </div>
    <div className="checkout-toolbar explorer-actions" role="group" aria-label="File actions">
      <button type="button" className="explorer-location"
        data-local-change={(directory ? options.decorations.folders.has(directory) : options.decorations.rootChanged) || undefined}
        title={directory ? 'Use root as destination · ' + directory : 'Destination · root'}
        onClick={() => setEntry(undefined)} disabled={!directory}>
        <FolderOpen /><span>{directory.split('/').at(-1) || 'Root'}</span>
      </button>
      <button type="button" className="icon-button" title={'New file in ' + target} aria-label="New file" disabled={busy} onClick={() => startCreate(false)}><FilePlus2 /></button>
      <button type="button" className="icon-button" title={'New folder in ' + target} aria-label="New folder" disabled={busy} onClick={() => startCreate(true)}><FolderPlus /></button>
      <button type="button" className="icon-button" title="Copy selected entry (⌘/Ctrl+C)" aria-label="Copy selected entry" disabled={busy || !options.entry} onClick={copyEntry}><Copy /></button>
      <button type="button" className="icon-button" title={'Paste into ' + target + ' (⌘/Ctrl+V)'} aria-label="Paste files" disabled={busy} onClick={() => importEntries(directory)}><ClipboardPaste /></button>
    </div>
    {create && <form className="checkout-toolbar" onSubmit={(event) => {
      event.preventDefault();
      void createEntry(create.directory, name, create.folder).then((created) => {
        if (created) { setCreate(undefined); list.current?.focus(); }
      });
    }} onKeyDown={(event) => {
      if (event.key === 'Escape') { setCreate(undefined); list.current?.focus(); }
    }}>
      <input autoFocus aria-label={create.folder ? 'Folder name' : 'File name'}
        placeholder={create.folder ? 'Folder name' : 'File name'} value={name} onChange={(event) => setName(event.target.value)} />
      <button type="submit" disabled={busy || !name.trim()}>Create</button>
      <button type="button" onClick={() => { setCreate(undefined); list.current?.focus(); }}>Cancel</button>
    </form>}
    {(actionError || error) && <div className="checkout-note checkout-failure" role="alert">{actionError || error}</div>}
    <div className={'checkout-split' + (selected ? ' checkout-has-detail' : '')}>
      <div className="checkout-list" ref={list} tabIndex={0} aria-label={key ? 'File results' : 'Files'}
        data-drop-root={dropTarget === '' || undefined}
        onClick={(event) => { if (event.target === event.currentTarget) setEntry(undefined); }}
        onKeyDown={(event) => {
          if ((!event.metaKey && !event.ctrlKey) || event.shiftKey || event.altKey || event.repeat || busy) return;
          if (event.key.toLowerCase() === 'c' && options.entry) { event.preventDefault(); copyEntry(); }
          if (event.key.toLowerCase() === 'v') { event.preventDefault(); importEntries(directory); }
        }}>
        {key ? <>
          {treeError && <div className="checkout-note" role="alert">{treeError}</div>}
          {searchResult?.entries.map((entry) => <TreeRow entry={entry} depth={0} key={entry.path} options={treeOptions} search />)}
          {searchResult?.entries.length === 0 && <div className="checkout-note">No matching files</div>}
          {searchResult?.truncated && <div className="checkout-note">Refine the search to see more files</div>}
        </> : <TreeBranch directory="" depth={0} options={treeOptions} />}
      </div>
      <Presence open={!!selected} variant="pane" className="checkout-detail-pane">
        {selected && <section className="checkout-detail" aria-label={selected} onKeyDown={(event) => {
          if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 's') {
            event.preventDefault();
            save();
          }
        }}>
          <div className="checkout-detail-header">
            <span title={selected}>{selected}{draft && ' •'}</span>
            {canEdit && markdown && <button type="button" onClick={() => setMode({ path: selected, preview: editing })}>
              {editing ? 'Preview' : 'Edit'}
            </button>}
            {canEdit && <button type="button" title="Save (⌘/Ctrl+S)" disabled={!draft || !!edits.saving} onClick={save}>
              {edits.saving === selected ? 'Saving…' : 'Save'}
            </button>}
            <button type="button" onClick={() => void reveal(selected)}>Reveal</button>
            <button type="button" className="icon-button" title="Close file" aria-label="Close file" onClick={() => {
              setSelected(null);
              setPreview(undefined);
              list.current?.focus();
            }}><X /></button>
          </div>
          {(previewError || saveError) && <div className="checkout-note checkout-failure" role="alert">
            {saveError || previewError}
            {saveError && <button type="button" disabled={!!edits.saving} onClick={() => {
              if (window.confirm('Discard unsaved edits and reload this file?')) edits.discard(selected);
            }}>Discard edits and reload</button>}
          </div>}
          <div className="checkout-preview-content" key={selected}>
            {editing
              ? <Suspense fallback={<div className="checkout-note" role="status">Loading editor…</div>}>
                <TextEditor path={selected} text={draft?.text ?? text ?? ''} original={draft?.original ?? text ?? ''}
                  onChange={(value) => edits.update(selected, draft?.original ?? text ?? '', value)} onSave={save} />
              </Suspense>
              : current
                ? <FilePreview preview={current.kind === 'text' && draft
                  ? { ...current, data: { ...current.data, text: draft.text } }
                  : current} />
                : <div className="checkout-note" role="status">Loading file…</div>}
          </div>
        </section>}
      </Presence>
    </div>
  </div>;
}
