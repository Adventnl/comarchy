import { useState } from 'react';
import { FolderOpen } from 'lucide-react';

export interface FolderActionsProps {
  busy: boolean;
  onOpenFolder: () => void;
  onClone: (url: string) => Promise<boolean>;
}

export function FolderActions({ busy, onOpenFolder, onClone }: FolderActionsProps) {
  const [url, setUrl] = useState('');

  return <div className="folder-actions">
    <button type="button" disabled={busy} onClick={onOpenFolder}><FolderOpen /> Open from Folder</button>
    <form className="folder-clone" onSubmit={(event) => {
      event.preventDefault();
      if (!busy && url.trim()) void onClone(url.trim()).then((cloned) => { if (cloned) setUrl(''); });
    }}>
      <input aria-label="GitHub repository URL" placeholder="GitHub repository URL" value={url}
        disabled={busy} spellCheck={false} autoCapitalize="off" autoCorrect="off"
        onChange={(event) => setUrl(event.target.value)} />
      <button className="primary" type="submit" disabled={busy || !url.trim()}>Clone</button>
    </form>
  </div>;
}
