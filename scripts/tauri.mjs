import { run } from '@tauri-apps/cli';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { mkdtemp, mkdir, readFile, rename, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const cache = fileURLToPath(new URL('../src-tauri/target/android-assets/', import.meta.url));
const license = fileURLToPath(new URL('./android-runtime/scrcpy-LICENSE', import.meta.url));
const sha256 = '8588238c9a5a00aa542906b6ec7e6d5541d9ffb9b5d0f6e1bc0e365e2303079e';

async function matches(file) {
  try {
    return createHash('sha256').update(await readFile(file)).digest('hex') === sha256;
  } catch (error) {
    if (error.code === 'ENOENT') return false;
    throw error;
  }
}

async function prepareServer() {
  const jar = join(cache, 'scrcpy-server');
  if (await matches(jar)) return jar;
  await mkdir(cache, { recursive: true });
  const staging = await mkdtemp(join(cache, 'stage-'));
  try {
    const download = join(staging, 'scrcpy-server');
    const result = spawnSync('curl', ['--fail', '--location', '--silent', '--show-error', '--retry', '3',
      '--connect-timeout', '15', '--output', download,
      'https://github.com/Genymobile/scrcpy/releases/download/v3.3.4/scrcpy-server-v3.3.4'], { stdio: 'inherit' });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error('Could not download the Android display server.');
    if (!(await matches(download))) throw new Error('Checksum mismatch for the Android display server.');
    await rename(download, jar);
    return jar;
  } finally {
    await rm(staging, { recursive: true, force: true });
  }
}

const args = process.argv.slice(2);
try {
  const separator = args.indexOf('--');
  const end = separator === -1 ? args.length : separator;
  if (['build', 'bundle', 'dev'].includes(args[0]) && !args.slice(0, end).some((arg) => ['-h', '--help'].includes(arg))) {
    const jar = await prepareServer();
    args.splice(end, 0, '--config', JSON.stringify({
      bundle: { resources: { [jar]: 'android-runtime/scrcpy-server', [license]: 'android-runtime/LICENSE' } },
    }));
  }
  await run(args, 'npm run tauri');
} catch (error) {
  console.error(`Comarchy build: ${error.message}`);
  process.exitCode = 1;
}
