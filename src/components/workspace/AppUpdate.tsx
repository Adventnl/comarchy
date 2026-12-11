import { Download } from 'lucide-react';
import { useAppUpdate } from '../../hooks/useAppUpdate';

export function AppUpdate() {
  const { version, updating, error, update } = useAppUpdate();
  if (!version) return null;
  return <div className="toolbar-update">
    <button type="button" className="text-button" disabled={updating} title={`Comarchy ${version}`}
      aria-describedby={error ? 'app-update-error' : undefined} onClick={() => void update()}>
      <Download aria-hidden="true" />{updating ? 'Updating…' : error ? 'Retry update' : 'Update'}
    </button>
    {error && <span className="toolbar-popover app-update-error" id="app-update-error" role="alert">{error}</span>}
  </div>;
}
