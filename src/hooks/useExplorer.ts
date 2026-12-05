import { useEffect, useMemo, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { Change, TextReply, TreeReply } from '../shared/types/checkout';
import { useCheckout } from './useCheckout';

export function useExplorer(cwd: string) {
  const { snapshot, error, refresh, revision } = useCheckout(cwd);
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
      void checkoutConnector.search(cwd, key, showHidden, showIgnored).then((result) => {
        if (current) { setSearchResult(result); setTreeError(''); }
      }).catch((reason) => { if (current) setTreeError(String(reason)); });
    }, 180);
    return () => { current = false; window.clearTimeout(timer); };
  }, [cwd, key, revision, showHidden, showIgnored]);

  useEffect(() => {
    if (!selected) return;
    let current = true;
    void checkoutConnector.preview(cwd, selected).then((data) => {
      if (current) { setPreview({ ...data, path: selected }); setPreviewError(''); }
    }).catch((reason) => { if (current) { setPreview(undefined); setPreviewError(String(reason)); } });
    return () => { current = false; };
  }, [cwd, selected, revision]);

  const options = {
    cwd, showHidden, showIgnored, revision, selected, folders, changes,
    open: (path: string) => { setSelected(path); setPreviewError(''); },
    toggle: (path: string) => setFolders((previous) => {
      const next = new Set(previous);
      if (!next.delete(path)) next.add(path);
      return next;
    }),
  };


  async function reveal(path: string) {
    try {
      await checkoutConnector.reveal(cwd, path);
    } catch (reason) {
      setPreviewError(String(reason));
    }
  }

  return { options, refresh, error, showHidden, setHidden, showIgnored, setIgnored, selected, setSelected, preview, setPreview,
    query, setQuery, key, searchResult, setSearchResult, treeError, setTreeError, previewError, reveal };
}
