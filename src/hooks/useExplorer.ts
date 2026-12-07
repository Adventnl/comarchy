import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { Change, TextReply, TreeReply } from '../shared/types/checkout';
import { previewMediaType } from '../shared/utils/files';
import { useCheckout } from './useCheckout';

type Preview = { path: string } & (
  | { kind: 'text'; data: TextReply }
  | { kind: 'media'; data: ArrayBuffer; mediaType: string }
  | { kind: 'error'; message: string }
);

export function useExplorer(cwd: string, plain: boolean) {
  const { snapshot, error, refresh, revision } = useCheckout(cwd, plain ? 'folder' : 'explorer');
  const [showHidden, setHidden] = useState(true);
  const [showIgnored, setIgnored] = useState(false);
  const [folders, setFolders] = useState(new Set<string>());
  const [selected, setSelected] = useState<string | null>(null);
  const [preview, setPreview] = useState<Preview>();
  const [query, setQuery] = useState('');
  const [searchResult, setSearchResult] = useState<TreeReply>();
  const [treeError, setTreeError] = useState('');
  const [previewError, setPreviewError] = useState('');
  const [actionError, setActionError] = useState('');
  const [busy, setBusy] = useState(false);
  const mutating = useRef(false);
  const [entry, setEntry] = useState<{ path: string; directory: boolean }>();
  const directory = entry?.directory ? entry.path : parentPath(entry?.path ?? '');
  const key = query.trim();
  const changes = useMemo(() => {
    const map = new Map<string, Change>();
    for (const change of snapshot?.changes ?? []) {
      map.set(change.path, change);
      if (change.oldPath) map.set(change.oldPath, { ...change, staged: 'D', unstaged: null });
    }
    return map;
  }, [snapshot]);

  const decorations = useMemo(() => {
    const folders = new Set<string>();
    const unpublished = new Set(snapshot?.unpublished);
    for (const path of [...changes.keys(), ...unpublished]) {
      for (let folder = parentPath(path); folder; folder = parentPath(folder)) {
        if (folders.has(folder)) break;
        folders.add(folder);
      }
    }
    return { folders, unpublished, rootChanged: folders.size > 0 || changes.size > 0 || unpublished.size > 0 };
  }, [changes, snapshot]);

  useEffect(() => {
    if (!key) return;
    let current = true;
    const timer = window.setTimeout(() => {
      void checkoutConnector.search(cwd, key, showHidden, showIgnored, plain).then((result) => {
        if (current) { setSearchResult(result); setTreeError(''); }
      }).catch((reason) => { if (current) setTreeError(String(reason)); });
    }, 180);
    return () => { current = false; window.clearTimeout(timer); };
  }, [cwd, key, revision, showHidden, showIgnored, plain]);

  useEffect(() => {
    if (!selected) return;
    let current = true;
    const mediaType = previewMediaType(selected);
    const read = async (): Promise<Preview> => mediaType
      ? { path: selected, kind: 'media', mediaType, data: await checkoutConnector.previewMedia(cwd, selected, plain) }
      : { path: selected, kind: 'text', data: await checkoutConnector.preview(cwd, selected, plain) };
    void read().then((data) => {
      if (current) setPreview(data);
    }).catch((reason) => {
      if (current) setPreview({ path: selected, kind: 'error', message: String(reason) });
    });
    return () => { current = false; };
  }, [cwd, selected, revision, plain]);

  const options = {
    cwd, plain, showHidden, showIgnored, revision, entry, folders, changes, decorations,
    open,
    toggle: (path: string) => {
      setEntry({ path, directory: true });
      setFolders((previous) => {
        const next = new Set(previous);
        if (!next.delete(path)) next.add(path);
        return next;
      });
    },
  };

  function open(path: string) {
    if (path !== selected) setPreview(undefined);
    setEntry({ path, directory: false });
    setSelected(path);
    setPreviewError('');
  }

  const perform = useCallback(async (action: () => Promise<void>) => {
    if (mutating.current) return false;
    mutating.current = true;
    setBusy(true);
    setActionError('');
    try {
      await action();
      return true;
    } catch (reason) {
      setActionError(String(reason));
      return false;
    } finally {
      setBusy(false);
      mutating.current = false;
    }
  }, []);

  const importEntries = useCallback((target: string, paths?: string[]) => {
    void perform(async () => {
      try {
        await checkoutConnector.importEntries(cwd, plain, target, paths);
        if (target) setFolders((previous) => new Set(previous).add(target));
      } finally {
        refresh();
      }
    });
  }, [cwd, plain, perform, refresh]);

  async function createEntry(target: string, name: string, folder: boolean) {
    return perform(async () => {
      await checkoutConnector.createEntry(cwd, plain, target, name, folder);
      if (target) setFolders((previous) => new Set(previous).add(target));
      const path = target ? target + '/' + name : name;
      if (folder) setEntry({ path, directory: true });
      else open(path);
      setQuery('');
      refresh();
    });
  }

  function copyEntry() {
    if (entry) void perform(() => checkoutConnector.copyEntry(cwd, plain, entry.path));
  }

  async function reveal(path: string) {
    try {
      await checkoutConnector.reveal(cwd, path, plain);
    } catch (reason) {
      setPreviewError(String(reason));
    }
  }

  return { options, refresh, error, showHidden, setHidden, showIgnored, setIgnored, selected, setSelected, preview, setPreview,
    query, setQuery, key, searchResult, setSearchResult, treeError, setTreeError, previewError, reveal, actionError, setActionError, busy, directory, setEntry, importEntries, createEntry, copyEntry };
}

export function parentPath(path: string) {
  return path.slice(0, Math.max(0, path.lastIndexOf('/')));
}
