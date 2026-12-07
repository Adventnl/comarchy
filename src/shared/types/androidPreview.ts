export interface AndroidProject {
  path: string;
  modules: string[];
}

export type AndroidLaunch = {
  live: boolean;
  avd: string;
} & ({ project: string; module: string; variant: string } | { apk: string });

export interface AndroidStatus {
  token: string;
  phase: 'starting' | 'building' | 'running' | 'reloading' | 'buildFailed' | 'stopping' | 'stopped' | 'failed';
  message?: string;
  avd: string;
  display: boolean;
}

export type AndroidInput =
  | { kind: 'touch'; action: 'down' | 'move' | 'up' | 'cancel'; x: number; y: number; width: number; height: number }
  | { kind: 'key'; key: string }
  | { kind: 'text'; text: string }
  | { kind: 'rotate' | 'reload' };
