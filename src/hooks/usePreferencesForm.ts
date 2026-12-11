import { useState } from 'react';
import { desktopConnector } from '../connectors/desktopConnector';
import type { Preferences } from '../shared/types/workspace';

export function usePreferencesForm(value: Preferences) {
  const [settings, setSettings] = useState(value);
  const [error, setError] = useState('');
  const [microphoneAllowed, setMicrophoneAllowed] = useState(false);
  const change = <Key extends keyof Preferences>(key: Key, data: Preferences[Key]) => {
    setSettings((current) => ({ ...current, [key]: data }));
  };
  async function chooseExecutable() {
    try {
      const path = await desktopConnector.choose({ title: 'Choose the Codex executable' });
      if (typeof path === 'string') change('codexPath', path);
    } catch (reason) {
      setError(String(reason));
    }
  }
  async function requestMicrophone() {
    setError('');
    try {
      await desktopConnector.requestMicrophone();
      setMicrophoneAllowed(true);
    } catch (reason) { setError(String(reason)); }
  }
  async function openFullDiskAccess() {
    setError('');
    try {
      await desktopConnector.openFullDiskAccess();
    } catch (reason) { setError(String(reason)); }
  }
  return { settings, change, chooseExecutable, error, microphoneAllowed, requestMicrophone, openFullDiskAccess };
}
