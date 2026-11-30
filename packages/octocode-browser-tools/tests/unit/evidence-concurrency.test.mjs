import test from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdtempSync,
  writeFileSync,
  rmSync,
  existsSync,
  readdirSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';

const reader = resolve(
  import.meta.dirname,
  '../../dist/engine/evidence-query.mjs'
);

test('concurrent oversized-row readers never observe a partially published cache file', async () => {
  const work = mkdtempSync(join(tmpdir(), 'evidence-concurrent-'));
  let child;
  try {
    const file = join(work, 'source.json');
    writeFileSync(file, JSON.stringify([{ body: 'x'.repeat(40000) }]));
    const args = [reader, '--file', file];
    const query = () =>
      spawnSync(process.execPath, args, { cwd: work, encoding: 'utf8' });
    const initial = query();
    assert.equal(initial.status, 0, initial.stderr);
    const indexDir = dirname(JSON.parse(initial.stdout).index);
    rmSync(join(indexDir, 'row-0.json'));
    const marker = join(work, 'writer-open'),
      release = join(work, 'release-writer');
    const preload = join(work, 'hold-writer.mjs');
    writeFileSync(
      preload,
      `
      import fs from 'node:fs';
      import {syncBuiltinESMExports} from 'node:module';
      const open = fs.openSync, write = fs.writeSync;
      let selected;
      fs.openSync = function(path, flags, ...args) {
        const fd = open.call(this, path, flags, ...args);
        if (String(path).includes('/row-0.json') && flags === 'wx') selected = fd;
        return fd;
      };
      fs.writeSync = function(fd, ...args) {
        if (fd === selected) {
          selected = undefined;
          fs.writeFileSync(${JSON.stringify(marker)}, 'ready');
          const end = Date.now() + 5000;
          while (!fs.existsSync(${JSON.stringify(release)}) && Date.now() < end)
            Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
        }
        return write.call(this, fd, ...args);
      };
      syncBuiltinESMExports();
    `
    );
    child = spawn(process.execPath, ['--import', preload, ...args], {
      cwd: work,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let firstError = '';
    child.stdout.resume();
    child.stderr.on('data', bytes => (firstError += bytes));
    const done = new Promise(finished => child.once('close', finished));
    const deadline = Date.now() + 5000;
    while (
      !existsSync(marker) &&
      Date.now() < deadline &&
      child.exitCode === null
    )
      await sleep(5);
    assert(
      existsSync(marker),
      `writer did not reach publication boundary: ${firstError}`
    );
    const second = query();
    writeFileSync(release, 'continue');
    assert.equal(await done, 0, firstError);
    assert.equal(second.status, 0, second.stderr);
    assert.equal(JSON.parse(second.stdout).rows[0].oversized, true);
    assert.equal(
      readdirSync(indexDir).some(name => name.endsWith('.tmp')),
      false
    );
  } finally {
    if (child?.exitCode === null) child.kill('SIGKILL');
    rmSync(work, { recursive: true, force: true });
  }
});
