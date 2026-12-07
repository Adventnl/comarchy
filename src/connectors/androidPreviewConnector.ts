import { Channel, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { AndroidInput, AndroidLaunch, AndroidProject, AndroidStatus } from '../shared/types/androidPreview';

export const androidPreviewConnector = {
  projects: (id: string) => invoke<AndroidProject[]>('android_projects', { id }),
  devices: (id: string, project: string | null) => invoke<string[]>('android_devices', { id, project }),
  start: (id: string, launch: AndroidLaunch) => invoke<void>('start_android_preview', { id, launch }),
  read: (id: string) => invoke<AndroidStatus | null>('read_android_preview', { id }),
  log: (id: string, deviceLog: boolean) => invoke<string>('android_preview_log', { id, deviceLog }),
  input: (id: string, token: string, input: AndroidInput) => invoke<void>('android_preview_input', { id, token, input }),
  stop: (id: string) => invoke<void>('stop_android_preview', { id }),
  subscribe: (id: string, token: string, subscription: string, receive: (packet: ArrayBuffer) => void) =>
    invoke<void>('subscribe_android_video', { id, token, subscription, channel: new Channel(receive) }),
  unsubscribe: (id: string, subscription: string) => invoke<void>('unsubscribe_android_video', { id, subscription }),
  acknowledge: (id: string, subscription: string, sequence: number) =>
    invoke<void>('acknowledge_android_video', { id, subscription, sequence }),
  takeRequest: () => invoke<string | null>('take_android_request'),
  onRequest: (receive: () => void) => listen('android-preview-requested', receive),
};
