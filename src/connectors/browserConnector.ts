import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export interface BrowserState {
  url: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  error: string | null;
}

export type BrowserBounds = { x: number; y: number; width: number; height: number };
export type BrowserAction = { type: 'navigate'; url: string } | { type: 'back' | 'forward' | 'reload' | 'stop' };

export const browserConnector = {
  viewport: (id: string, bounds: BrowserBounds | null) => invoke<BrowserState>('browser_viewport', { id, bounds }),
  act: (id: string, action: BrowserAction) => invoke<void>('browser_action', { id, action }),
  takeRequests: () => invoke<string[]>('take_browser_requests'),
  onRequest: (handler: () => void) => listen('browser-requested', handler),
};
