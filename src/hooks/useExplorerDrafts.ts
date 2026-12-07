import { useRef, useState } from 'react';
import { checkoutConnector } from '../connectors/checkoutConnector';

export function useExplorerDrafts(cwd: string, plain: boolean, refresh: () => void) {
  const [drafts, setDrafts] = useState(new Map<string, { original: string; text: string }>());
  const [saving, setSaving] = useState<string>();
  const [errors, setErrors] = useState(new Map<string, string>());
  const inFlight = useRef(false);

  function update(path: string, original: string, text: string) {
    setDrafts((previous) => {
      const next = new Map(previous);
      const base = previous.get(path)?.original ?? original;
      if (base === text && path !== saving) next.delete(path);
      else next.set(path, { original: base, text });
      return next;
    });
  }

  function clearError(path: string) {
    setErrors((previous) => {
      const next = new Map(previous);
      next.delete(path);
      return next;
    });
  }

  function discard(path: string) {
    setDrafts((previous) => {
      const next = new Map(previous);
      next.delete(path);
      return next;
    });
    clearError(path);
    refresh();
  }

  async function save(path: string, onSaved: (text: string) => void) {
    const draft = drafts.get(path);
    if (!draft || inFlight.current) return;
    inFlight.current = true;
    setSaving(path);
    clearError(path);
    try {
      await checkoutConnector.saveFile(cwd, plain, path, draft.original, draft.text);
      onSaved(draft.text);
      setDrafts((previous) => {
        const next = new Map(previous);
        const latest = next.get(path);
        if (!latest || latest.text === draft.text) next.delete(path);
        else next.set(path, { original: draft.text, text: latest.text });
        return next;
      });
      refresh();
    } catch (reason) {
      setErrors((previous) => new Map(previous).set(path, String(reason)));
    } finally {
      inFlight.current = false;
      setSaving(undefined);
    }
  }

  return { drafts, saving, errors, update, discard, save };
}
