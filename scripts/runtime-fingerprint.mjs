import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { lstat, readdir, readlink } from 'node:fs/promises';
import { join } from 'node:path';

const root = process.argv[2];
const fingerprint = createHash('sha256');

async function fingerprintDirectory(directory) {
  for (const name of (await readdir(join(root, directory))).sort()) {
    const relative = join(directory, name);
    const path = join(root, relative);
    const entry = await lstat(path);

    if (entry.isDirectory()) {
      fingerprint.update(JSON.stringify([relative, 'directory']));
      await fingerprintDirectory(relative);
    } else if (entry.isSymbolicLink()) {
      fingerprint.update(JSON.stringify([relative, 'link', await readlink(path)]));
    } else if (entry.isFile()) {
      const content = createHash('sha256');
      for await (const chunk of createReadStream(path)) content.update(chunk);
      fingerprint.update(JSON.stringify([relative, entry.mode & 0o777, content.digest('hex')]));
    } else {
      throw new Error(`Unsupported runtime file: ${relative}`);
    }
  }
}

await fingerprintDirectory('');
console.log(fingerprint.digest('hex'));
