import { useCallback, useEffect, useRef, useState } from 'react';
import { codexConnector } from '../connectors/codexConnector';
import { workspaceConnector } from '../connectors/workspaceConnector';
import type { HistoryPage } from '../shared/types/history';
import type { HistoryThread } from '../shared/types/workspace';

const emptyPage: HistoryPage = { data: [], nextCursor: null };

export function useHistoryWorktrees(roots: string[]) {
  const key = JSON.stringify([...new Set(roots)].sort());
  const cache = useRef(new Map<string, string[]>());
  const [result, setResult] = useState<{ key: string; paths: Map<string, string[]> }>();

  useEffect(() => {
    const pending: string[] = JSON.parse(key);
    const paths = new Map<string, string[]>();
    let disposed = false;
    let next = 0;

    async function discover() {
      while (!disposed && next < pending.length) {
        const root = pending[next++]!;
        const known = cache.current.get(root);
        if (known) {
          paths.set(root, known);
          continue;
        }
        try {
          const worktrees = await workspaceConnector.worktrees(root, false);
          const discovered = worktrees.map((tree) => tree.path);
          cache.current.set(root, discovered);
          paths.set(root, discovered);
        } catch {
          // A missing checkout can still have conversations under its saved paths.
        }
      }
    }

    void Promise.all(Array.from({ length: Math.min(4, pending.length) }, discover)).then(() => {
      if (!disposed) setResult({ key, paths });
    });
    return () => { disposed = true; };
  }, [key]);

  return result?.key === key ? result.paths : undefined;
}

export function useHistory(cwds: string[] | undefined, query: string) {
  const paths = cwds && JSON.stringify([...new Set(cwds)].sort());
  const [page, setPage] = useState<HistoryPage>(emptyPage);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const request = useRef<symbol | null>(null);
  const sequence = useRef(0);

  const load = useCallback((cursor: string | null, visit: number) => {
    if (!paths || request.current) return;
    const token = Symbol();
    request.current = token;
    setLoading(true);
    setError('');
    void codexConnector.history(JSON.parse(paths), query || null, cursor)
      .then((next) => {
        if (visit !== sequence.current) return;
        setPage((previous) => {
          const threads = new Map(cursor ? previous.data.map((thread) => [thread.id, thread]) : []);
          for (const thread of next.data) {
            if (!threads.has(thread.id)) threads.set(thread.id, thread);
          }
          return { data: [...threads.values()], nextCursor: next.nextCursor === cursor ? null : next.nextCursor };
        });
      }).catch((reason) => {
        if (visit === sequence.current) setError(String(reason));
      }).finally(() => {
        if (request.current === token) request.current = null;
        if (visit === sequence.current) setLoading(false);
      });
  }, [paths, query]);

  useEffect(() => {
    const visit = ++sequence.current;
    setPage(emptyPage);
    setError('');
    setLoading(true);
    const timer = window.setTimeout(() => load(null, visit), query ? 175 : 0);
    return () => {
      window.clearTimeout(timer);
      sequence.current++;
      request.current = null;
    };
  }, [load, query]);

  const loadMore = useCallback(() => {
    if (!loading && page.nextCursor) load(page.nextCursor, sequence.current);
  }, [load, loading, page.nextCursor]);

  return {
    page, loading, error, loadMore,
    retry: () => { if (!loading) load(page.nextCursor, sequence.current); },
  };
}

export function useHistoryDetail() {
  const [detail, setDetail] = useState<HistoryThread | null>(null);
  const [detailError, setDetailError] = useState('');
  const inspection = useRef(0);

  useEffect(() => () => { inspection.current++; }, []);

  function inspect(thread: HistoryThread) {
    const visit = ++inspection.current;
    setDetail(thread);
    setDetailError('');
    void codexConnector.inspect(thread.id)
      .then((next) => { if (visit === inspection.current) setDetail(next); })
      .catch((reason) => { if (visit === inspection.current) setDetailError(String(reason)); });
  }

  const clearDetail = useCallback(() => {
    inspection.current++;
    setDetail(null);
    setDetailError('');
  }, []);

  return { detail, detailError, inspect, clearDetail };
}
