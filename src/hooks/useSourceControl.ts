import { desktopConnector } from '../connectors/desktopConnector';
import { useEffect, useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';
import type { GitAction, TextReply } from '../shared/types/checkout';
import { useGitOutput } from './useGitOutput';
import { useCheckout } from './useCheckout';

interface Detail {
  title: string;
  reply: TextReply;
  diff: boolean;
}

const labels: Record<GitAction['kind'], string> = {
  stage: 'Stage', unstage: 'Unstage', stageAll: 'Stage all', unstageAll: 'Unstage all',
  discard: 'Discard', diff: 'Diff', commit: 'Commit', generateCommitMessage: 'Generate commit message', prMergeMain: 'PR & Merge into main',
  fetch: 'Fetch', pull: 'Pull', push: 'Push', createBranch: 'Create branch', branches: 'List branches',
  stash: 'Stash', stashPop: 'Apply stash', history: 'Commit history', compare: 'Compare branches',
};

export function useSourceControl(cwd: string) {
  const { snapshot, refresh, error: statusError, revision } = useCheckout(cwd);
  const [message, setMessage] = useState('');
  const [aiMerge, setAiMerge] = useState(false);
  const { output, startOutput, dismissOutput } = useGitOutput();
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
    const log = startOutput(labels[action.kind]);
    try {
      const reply = await checkoutConnector.git(cwd, action, log.write);
      if (result) {
        setDetail({ ...result, reply: { ...reply, text: reply.text || 'No changes.' } });
      } else if (action.kind === 'generateCommitMessage') {
        setMessage(reply.text);
      } else {
        refresh();
      }
      log.finish(true, action.kind === 'prMergeMain' ? reply.text : undefined);
      return true;
    } catch (reason) {
      log.finish(false, String(reason));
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
    } else if (value === 'unstageAll') {
      void run({ kind: value });
    } else if (value === 'stash' || value === 'stashPop') {
      const isPop = value === 'stashPop';
      void confirm(isPop ? 'Apply the latest stash to this checkout?' : 'Move tracked and untracked changes into a new stash?', isPop ? 'Apply stash' : 'Stash changes').then((approved) => {
        if (approved) void run(isPop ? { kind: 'stashPop', confirmed: true } : { kind: 'stash', message: '', confirmed: true });
      });
    }
  };

  return { snapshot, refresh, statusError, message, setMessage, aiMerge, setAiMerge, output, dismissOutput, failure, busy, detail, setDetail, branches, branch, setBranch, newBranch, setNewBranch, mode, setMode, locked, run, confirm, menu };
}
