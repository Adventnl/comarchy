import { useEffect, useRef, useState } from 'react';
import { codexConnector } from '../connectors/codexConnector';
import type { HistoryPage } from '../shared/types/history';
import type { HistoryThread } from '../shared/types/workspace';

export function useHistory(cwds: string[]) {
  const [query, setQuery] = useState('');
  const [page, setPage] = useState<HistoryPage>({ data: [], nextCursor: null });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [detail, setDetail] = useState<HistoryThread | null>(null);
  const [detailError, setDetailError] = useState('');
  const sequence = useRef(0);
  const inspection = useRef(0);
  const paths = cwds.join('\0');
  const load = (cursor: string | null, visit: number) => {
    setLoading(true);
    setError('');
    return codexConnector.history(paths.split('\0'), query.trim() || null, cursor)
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
    return () => { window.clearTimeout(timer); sequence.current++; inspection.current++; };
  }, [paths, query]);

  const inspect = (thread: HistoryThread) => {
    const request = ++inspection.current;
    setDetail(thread);
    setDetailError('');
    void codexConnector.inspect(thread.id)
      .then((next) => { if (request === inspection.current) setDetail(next); })
      .catch((reason) => { if (request === inspection.current) setDetailError(String(reason)); });
  };

  function changeQuery(value: string) {
    inspection.current++;
    setDetail(null);
    setQuery(value);
  }

  return { query, changeQuery, page, loading, error, detail, detailError, inspect,
    loadMore: () => { if (!loading && page.nextCursor) void load(page.nextCursor, sequence.current); } };
}
