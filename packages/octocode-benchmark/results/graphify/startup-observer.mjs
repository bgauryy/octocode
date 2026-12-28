// Observe the actual image, even on builds predating runtime spans. Never log
// arguments, environment values, source or paths. The parent knows the two
// permitted paths and compares their hashes after the child has exited.
import { createHash } from 'node:crypto';
import { subscribe } from 'node:diagnostics_channel';
import { realpathSync } from 'node:fs';
import { isAbsolute } from 'node:path';

subscribe('child_process', ({ process: child }) => {
  child.once('spawn', () => {
    if (!isAbsolute(child.spawnfile)) return;
    const image = createHash('sha256')
      .update(realpathSync(child.spawnfile))
      .digest('hex');
    const schema = child.spawnargs.includes('schema');
    process.stderr.write(`graph-probe ${image} ${Number(schema)}\n`);
  });
});
