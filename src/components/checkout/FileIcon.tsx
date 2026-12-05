import { File, FileCode2, FileImage, FileJson, FileText, Folder, FolderOpen, Link2 } from 'lucide-react';
import type { FileEntry } from '../../shared/types/checkout';
import { dataExtensions, fileExtension, imageExtensions, sourceExtensions } from '../../shared/utils/files';

export function FileIcon({ entry, expanded = false }: { entry: FileEntry; expanded?: boolean }) {
  if (entry.directory) return expanded ? <FolderOpen /> : <Folder />;
  if (entry.symlink) return <Link2 />;
  const ext = fileExtension(entry.name);
  if (sourceExtensions.has(ext)) return <FileCode2 />;
  if (dataExtensions.has(ext)) return <FileJson />;
  if (imageExtensions.has(ext)) return <FileImage />;
  if (['md', 'txt', 'readme', 'license'].includes(ext)) return <FileText />;
  return <File />;
}

