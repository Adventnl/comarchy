import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type { DragDropEvent } from '@tauri-apps/api/webview';
import { listen } from '@tauri-apps/api/event';
import type { BranchPage, CheckoutStatus, GitAction, PullRequest, TextReply, TreeReply } from '../shared/types/checkout';

type Progress = (line: string) => void;

export const checkoutConnector = {
  switchBranch: (cwd: string, branch: string, onProgress: Progress) =>
    invoke<string>('checkout_switch_branch', { cwd, branch, onProgress: new Channel(onProgress) }),
  branch: (cwd: string) =>
    invoke<string | null>('checkout_branch', { cwd }),
  branches: (cwd: string, query: string, offset: number) =>
    invoke<BranchPage>('checkout_branches', { cwd, query, offset }),
  mergeBranch: (cwd: string, branch: string, base: string, name: string, onProgress: Progress) =>
    invoke<PullRequest>('checkout_pr_merge', { cwd, branch, base, name, onProgress: new Channel(onProgress) }),
  fetchBranches: (cwd: string, onProgress: Progress) =>
    invoke<void>('checkout_fetch_branches', { cwd, onProgress: new Channel(onProgress) }),
  watch: (cwd: string, plain: boolean) =>
    invoke<string>('checkout_watch', { cwd, plain }),
  unwatch: (cwd: string) =>
    invoke<void>('checkout_unwatch', { cwd }),
  status: (cwd: string, explorer = false) =>
    invoke<CheckoutStatus>(explorer ? 'checkout_explorer_status' : 'checkout_status', { cwd }),
  tree: (cwd: string, directory: string, showHidden: boolean, showIgnored: boolean, plain: boolean) =>
    invoke<TreeReply>('checkout_tree', { cwd, directory, showHidden, showIgnored, plain }),
  search: (cwd: string, query: string, showHidden: boolean, showIgnored: boolean, plain: boolean) =>
    invoke<TreeReply>('checkout_search', { cwd, query, showHidden, showIgnored, plain }),
  preview: (cwd: string, path: string, plain: boolean) =>
    invoke<TextReply>('checkout_preview', { cwd, path, plain }),
  previewMedia: async (cwd: string, path: string, plain: boolean) => {
    const data = await invoke<ArrayBuffer | number[]>('checkout_preview_media', { cwd, path, plain });
    return Array.isArray(data) ? Uint8Array.from(data).buffer : data;
  },
  reveal: (cwd: string, path: string, plain: boolean) =>
    invoke<void>('checkout_reveal', { cwd, path, plain }),
  createEntry: (cwd: string, plain: boolean, directory: string, name: string, folder: boolean) =>
    invoke<void>('checkout_create_entry', { cwd, plain, directory, name, folder }),
  saveFile: (cwd: string, plain: boolean, path: string, original: string, text: string) =>
    invoke<void>('checkout_save_file', { cwd, plain, path, original, text }),
  copyEntry: (cwd: string, plain: boolean, path: string) =>
    invoke<void>('checkout_copy_entry', { cwd, plain, path }),
  importEntries: (cwd: string, plain: boolean, directory: string, paths?: string[]) =>
    invoke<void>('checkout_import_entries', { cwd, plain, directory, paths }),
  onFileDrop: (receive: (event: DragDropEvent) => void) =>
    getCurrentWebview().onDragDropEvent(({ payload }) => receive(payload)),
  git: (cwd: string, action: GitAction, onProgress?: Progress) =>
    invoke<TextReply>('checkout_git', { cwd, action, onProgress: new Channel(onProgress) }),
  onChange: (receive: (cwd: string) => void) =>
    listen<string>('checkout-changed', ({ payload }) => receive(payload)),
};
