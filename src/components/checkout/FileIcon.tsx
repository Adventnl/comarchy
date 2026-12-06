import { Archive, Braces, Coffee, File, FileCode2, FileImage, FileText, Folder, FolderOpen, Link2, LockKeyhole, Settings2, SquareTerminal, Table2 } from 'lucide-react';
import {
  siC, siCplusplus, siCss, siDocker, siGit, siGo, siHtml5, siJavascript, siJson, siKotlin,
  siLua, siMarkdown, siPhp, siPython, siReact, siRuby, siRust, siSvelte, siSwift,
  siTypescript, siVuedotjs, siYaml,
} from 'simple-icons';
import type { FileEntry } from '../../shared/types/checkout';
import { checkoutFileName, dataExtensions, fileExtension, imageMediaTypes, sourceExtensions } from '../../shared/utils/files';

interface BrandIcon {
  path: string;
}

const brands: Record<string, [BrandIcon, string]> = {
  c: [siC, '#a8b9d5'], h: [siC, '#a8b9d5'], cpp: [siCplusplus, '#78a9ef'], hpp: [siCplusplus, '#78a9ef'],
  css: [siCss, '#b99af0'], scss: [siCss, '#e697bd'], docker: [siDocker, '#6db4fc'],
  git: [siGit, '#ed896f'], go: [siGo, '#6bc7dc'], html: [siHtml5, '#f49473'],
  js: [siJavascript, '#efd06f'], json: [siJson, '#e2cf86'], kt: [siKotlin, '#bb9af0'],
  lua: [siLua, '#9aa9f7'], md: [siMarkdown, '#9cc8fa'], php: [siPhp, '#a7afe7'],
  py: [siPython, '#83bafb'], jsx: [siReact, '#7bd8ec'], rb: [siRuby, '#f08c93'],
  rs: [siRust, '#edaa87'], svelte: [siSvelte, '#fa9b7d'], swift: [siSwift, '#f5a183'],
  ts: [siTypescript, '#7ab7f7'], tsx: [siReact, '#9eadfc'], vue: [siVuedotjs, '#78d3ad'],
  yaml: [siYaml, '#e8a8b4'],
};

const aliases: Record<string, string> = {
  bash: 'shell', zsh: 'shell', sh: 'shell', fish: 'shell', command: 'shell', ps1: 'shell', bat: 'shell', cmd: 'shell',
  cc: 'cpp', cxx: 'cpp', hh: 'hpp', htm: 'html', kts: 'kt', pyw: 'py', pyi: 'py',
  markdown: 'md', mdx: 'md', mjs: 'js', cjs: 'js', mts: 'ts', cts: 'ts',
  jsonc: 'json', yml: 'yaml', gitignore: 'git', gitattributes: 'git', gitmodules: 'git',
};

function fileKind(name: string) {
  if (/^(?:dockerfile|containerfile)(?:\.|$)/.test(name)) return 'docker';
  if (/^(?:\.env(?:\.|$)|makefile$|\.editorconfig$)/.test(name)) return 'settings';
  const extension = fileExtension(name);
  return Object.hasOwn(aliases, extension) ? aliases[extension]! : extension;
}

export function FileIcon({ entry, expanded = false }: { entry: FileEntry; expanded?: boolean }) {
  if (entry.directory) return expanded ? <FolderOpen aria-hidden="true" /> : <Folder aria-hidden="true" />;
  if (entry.symlink) return <Link2 aria-hidden="true" />;
  const kind = fileKind(checkoutFileName(entry.name).toLowerCase());
  const brand = Object.hasOwn(brands, kind) ? brands[kind] : undefined;
  if (brand) return <svg aria-hidden="true" className="checkout-type-icon" viewBox="0 0 24 24" style={{ color: brand[1] }}>
    <path d={brand[0].path} fill="currentColor" />
  </svg>;

  if (kind === 'java') return <Coffee className="checkout-type-icon file-java" aria-hidden="true" />;
  if (kind === 'shell') return <SquareTerminal className="checkout-type-icon file-shell" aria-hidden="true" />;
  if (kind === 'pdf') return <FileText className="checkout-type-icon file-pdf" aria-hidden="true" />;
  if (['doc', 'docx', 'rtf', 'odt'].includes(kind)) return <FileText className="checkout-type-icon file-document" aria-hidden="true" />;
  if (imageMediaTypes.has(kind)) return <FileImage className="checkout-type-icon file-image" aria-hidden="true" />;
  if (['csv', 'tsv', 'xlsx', 'xls', 'ods', 'sql'].includes(kind)) return <Table2 className="checkout-type-icon file-shell" aria-hidden="true" />;
  if (['zip', 'gz', 'tar', '7z', 'rar'].includes(kind)) return <Archive aria-hidden="true" />;
  if (kind === 'lock') return <LockKeyhole aria-hidden="true" />;
  if (['settings', 'ini', 'conf', 'toml'].includes(kind)) return <Settings2 aria-hidden="true" />;
  if (dataExtensions.has(kind)) return <Braces aria-hidden="true" />;
  if (sourceExtensions.has(kind)) return <FileCode2 aria-hidden="true" />;
  if (['txt', 'readme', 'license'].includes(kind)) return <FileText aria-hidden="true" />;
  return <File aria-hidden="true" />;
}
