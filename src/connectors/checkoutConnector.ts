import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { BranchPage, CheckoutStatus, GitAction, PullRequest, TextReply, TreeReply } from '../shared/types/checkout';

export const checkoutConnector = {
  switchBranch: (cwd: string, branch: string) =>
    invoke<string>('checkout_switch_branch', { cwd, branch }),
  branch: (cwd: string) =>
    invoke<string | null>('checkout_branch', { cwd }),
  branches: (cwd: string, query: string, offset: number) =>
    invoke<BranchPage>('checkout_branches', { cwd, query, offset }),
  mergeBranch: (cwd: string, branch: string, base: string, name: string) =>
    invoke<PullRequest>('checkout_pr_merge', { cwd, branch, base, name }),
  fetchBranches: (cwd: string) =>
    invoke<void>('checkout_fetch_branches', { cwd }),
  watch: (cwd: string) =>
    invoke<string>('checkout_watch', { cwd }),
  unwatch: (cwd: string) =>
    invoke<void>('checkout_unwatch', { cwd }),
  status: (cwd: string) =>
    invoke<CheckoutStatus>('checkout_status', { cwd }),
  tree: (cwd: string, directory: string, showHidden: boolean, showIgnored: boolean) =>
    invoke<TreeReply>('checkout_tree', { cwd, directory, showHidden, showIgnored }),
  search: (cwd: string, query: string, showHidden: boolean, showIgnored: boolean) =>
    invoke<TreeReply>('checkout_search', { cwd, query, showHidden, showIgnored }),
  preview: (cwd: string, path: string) =>
    invoke<TextReply>('checkout_preview', { cwd, path }),
  previewMedia: async (cwd: string, path: string) => {
    const data = await invoke<ArrayBuffer | number[]>('checkout_preview_media', { cwd, path });
    return Array.isArray(data) ? Uint8Array.from(data).buffer : data;
  },
  reveal: (cwd: string, path: string) =>
    invoke<void>('checkout_reveal', { cwd, path }),
  git: (cwd: string, action: GitAction) =>
    invoke<TextReply>('checkout_git', { cwd, action }),
  onChange: (receive: (cwd: string) => void) =>
    listen<string>('checkout-changed', ({ payload }) => receive(payload)),
};
