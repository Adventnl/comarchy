import { desktopConnector } from '../connectors/desktopConnector';
import { useEffect, useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { GitAction, TextReply } from '../shared/types/checkout';
import { useCheckout } from './useCheckout';

interface Detail {
  title: string;
  reply: TextReply;
  diff: boolean;
}

export function useSourceControl(cwd: string) {
  const { snapshot, refresh, error: statusError, revision } = useCheckout(cwd);
  const [message, setMessage] = useState('');
  const [feedback, setFeedback] = useState('');
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);
  const [detail, setDetail] = useState<Detail>();
  const [branches, setBranches] = useState<string[]>([]);
  const [branch, setBranch] = useState('');
  const [newBranch, setNewBranch] = useState('');
  const [mode, setMode] = useState<'createBranch' | 'compare'>();
  const actionLock = useRef(false);
  const locked = busy || !!snapshot?.locked;

  const run = async (action: GitAction, result?: { title: string; diff: boolean }) => {
    if (actionLock.current) return false;
    actionLock.current = true;
    setBusy(true);
    setFailure('');
    setFeedback('');
    try {
      const output = await checkoutConnector.git(cwd, action);
      if (result) {
        setDetail({ ...result, reply: { ...output, text: output.text || 'No changes.' } });
      } else {
        const messages: Partial<Record<GitAction['kind'], string>> = {
          commit: 'Committed', fetch: 'Fetched', push: 'Pushed', pull: 'Pulled', createBranch: 'Branch created',
          stash: 'Changes stashed', stashPop: 'Stash restored',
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
    if (mode !== 'compare') return;
    let current = true;
    void checkoutConnector.git(cwd, { kind: 'branches' }).then(({ text }) => {
      if (current) setBranches(text.trim().split('\n').filter(Boolean));
    }).catch((reason) => { if (current) setFailure(String(reason)); });
    return () => { current = false; };
  }, [cwd, mode, revision]);

  const confirm = async (question: string, label: string) => {
    try {
      return await desktopConnector.confirm(question, { title: label, kind: 'warning', okLabel: label, cancelLabel: 'Cancel' });
    } catch (reason) {
      setFailure(String(reason));
      return false;
    }
  };

  const menu = (value: string) => {
    setMode(undefined);
    if (value === 'createBranch' || value === 'compare') {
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

  return { snapshot, refresh, statusError, message, setMessage, feedback, failure, busy, detail, setDetail, branches, branch, setBranch, newBranch, setNewBranch, mode, setMode, locked, run, confirm, menu };
}
