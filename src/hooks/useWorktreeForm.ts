import { useEffect, useRef, useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';
import { workspaceConnector } from '../connectors/workspaceConnector';

export function useWorktreeForm(cwd: string, onCreated: (path: string) => void) {
  const [branch, setBranch] = useState('');
  const [path, setPath] = useState('');
  const [base, setBase] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const submitting = useRef(false);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  async function create() {
    if (submitting.current) return;
    submitting.current = true;
    setBusy(true);
    setError('');
    try {
      const worktree = await workspaceConnector.createWorktree(cwd, path.trim(), branch.trim(), base.trim() || null);
      if (mounted.current) onCreated(worktree.path);
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    } finally {
      submitting.current = false;
      if (mounted.current) setBusy(false);
    }
  }

  async function choosePath() {
    try {
      const suffix = branch.replace(/[^a-zA-Z0-9_-]/g, '-') || 'worktree';
      const chosen = await desktopConnector.chooseSavePath({
        title: 'Choose a new worktree path',
        defaultPath: cwd + '-' + suffix,
      });
      if (chosen && mounted.current) setPath(chosen);
    } catch (reason) {
      if (mounted.current) setError(String(reason));
    }
  }

  return { branch, setBranch, path, setPath, base, setBase, error, busy, create, choosePath };
}
