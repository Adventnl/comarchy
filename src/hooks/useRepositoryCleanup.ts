import { useEffect, useRef, useState } from 'react';
import { workspaceConnector } from '../connectors/workspaceConnector';
import type { CleanupProgress, RepositoryCleanup } from '../shared/types/workspace';

export function useRepositoryCleanup(workspaceId: string, ids: string[]) {
  const [phase, setPhase] = useState<'scan' | 'review' | 'apply' | 'done'>('scan');
  const [results, setResults] = useState<RepositoryCleanup[]>([]);
  const [error, setError] = useState('');
  const [attempt, setAttempt] = useState(0);
  const [progress, setProgress] = useState<CleanupProgress>();
  const [outcomes, setOutcomes] = useState(() => new Map<string, string | null>());
  const [finished, setFinished] = useState<{ total: number; cleaned: number; failed: number }>();
  const applying = useRef(false);

  useEffect(() => {
    let scanning = true;
    void workspaceConnector.cleanRepositories(workspaceId, ids, (value) => {
      if (scanning) setProgress(value);
    }).then((results) => {
      if (!scanning) return;
      scanning = false;
      setResults(results);
      setPhase('review');
    }).catch((reason) => {
      if (!scanning) return;
      scanning = false;
      setError(String(reason));
      setPhase('review');
    });
    return () => { scanning = false; };
  }, [workspaceId, ids, attempt]);

  const planned = results.filter((entry) => !entry.error && entry.output.trim());
  async function apply() {
    if (phase !== 'review' || !planned.length || applying.current) return;
    applying.current = true;
    setError('');
    setProgress(undefined);
    setPhase('apply');
    try {
      const cleaned = await workspaceConnector.cleanRepositories(workspaceId, planned.map(({ id }) => id), (value) => {
        if (!applying.current) return;
        setProgress(value);
        if (!value.name) setOutcomes((previous) => new Map(previous).set(value.id, value.error));
      }, planned);
      const byId = new Map(cleaned.map((result) => [result.id, result]));
      setResults(results.map((result) => byId.get(result.id) ?? result));
      const failed = cleaned.filter((result) => result.error).length;
      setFinished({
        total: planned.length,
        cleaned: cleaned.length - failed,
        failed,
      });
    } catch (reason) {
      setError(String(reason));
    } finally {
      applying.current = false;
      setPhase('done');
    }
  }

  function rescan() {
    setPhase('scan');
    setError('');
    setResults([]);
    setProgress(undefined);
    setOutcomes(new Map());
    setFinished(undefined);
    setAttempt((value) => value + 1);
  }

  return { phase, results, error, progress, outcomes, plannedCount: planned.length, finished, canApply: phase === 'review' && !!planned.length, apply, rescan };
}
