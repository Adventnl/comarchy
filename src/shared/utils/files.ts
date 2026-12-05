export function fileName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

export function checkoutFileName(path: string) {
  return path.slice(path.lastIndexOf('/') + 1);
}

export function fileExtension(path: string) {
  const name = checkoutFileName(path).toLowerCase();
  return name.includes('.') ? name.slice(name.lastIndexOf('.') + 1) : name;
}

export const sourceExtensions = new Set(['c', 'cpp', 'cs', 'css', 'go', 'h', 'hpp', 'html', 'java', 'js', 'jsx', 'kt', 'lua', 'mjs', 'php', 'py', 'rb', 'rs', 'sh', 'sql', 'swift', 'ts', 'tsx', 'xml', 'zsh']);
export const dataExtensions = new Set(['json', 'jsonc', 'toml', 'yaml', 'yml']);
export const imageExtensions = new Set(['avif', 'gif', 'ico', 'jpeg', 'jpg', 'png', 'svg', 'webp']);
