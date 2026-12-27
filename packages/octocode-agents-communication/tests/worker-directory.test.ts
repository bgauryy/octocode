import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { tempWorkspace } from './helpers.ts';
import { runtime } from './store-support.ts';

const { workerDirectory } = runtime;
const stamped = (root: string, name: string, pid: string) => {
  const directory = join(root, name);
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, '.pid'), pid);
  return directory;
};
const workers = (root: string) => readdirSync(root).filter(name => name.startsWith('octocode-worker-'));

test('a worker whose socket fits lives under the home tmp folder, and os.tmpdir() gets nothing', t => {
  const root = join(tempWorkspace(t, 'w', { real: true }), 't');
  const fallback = tempWorkspace(t, 'wf', { real: true });
  const before = new Set(workers(tmpdir()));
  const fits = Buffer.byteLength(join(root, 'octocode-worker-xxxxxx', 'inbox.sock')) <= runtime.nativeIo.UNIX_SOCKET_PATH_MAX;
  const directory = workerDirectory.createWorkerDirectory(root, fallback);
  assert.equal(directory.startsWith(fits ? root : fallback), true);
  assert.equal(existsSync(join(directory, '.pid')), true);
  assert.deepEqual(workers(tmpdir()).filter(name => !before.has(name)), []);
});

test('a home too deep for the worker socket falls back to the given folder', t => {
  const deep = join(tempWorkspace(t, 'wd', { real: true }), 'd'.repeat(120));
  const fallback = tempWorkspace(t, 'wf', { real: true });
  const directory = workerDirectory.createWorkerDirectory(deep, fallback);
  assert.equal(directory.startsWith(fallback), true);
  assert.equal(existsSync(deep), false);
});

test('a start sweeps worker directories of dead pids and keeps those of live ones', t => {
  const root = tempWorkspace(t, 'worker-sweep-', { real: true });
  const dead = spawnSync(process.execPath, ['-e', '']);
  const gone = String(dead.pid);
  const leftover = stamped(root, 'octocode-worker-dead', gone);
  const live = stamped(root, 'octocode-worker-live', String(process.pid));
  const mixed = stamped(root, 'octocode-worker-mixed', `${gone} ${process.pid}`);
  const other = stamped(root, 'unrelated-dir', gone);
  const old = new Date(Date.now() - 3600_000);
  const unmarked = join(root, 'octocode-worker-unmarked');
  mkdirSync(unmarked);
  utimesSync(unmarked, old, old);
  const fresh = join(root, 'octocode-worker-fresh');
  mkdirSync(fresh);

  const removed = workerDirectory.sweepWorkerDirectories(root);
  assert.deepEqual(removed.sort(), ['octocode-worker-dead', 'octocode-worker-unmarked']);
  assert.equal(existsSync(leftover), false);
  assert.equal(existsSync(unmarked), false);
  for (const kept of [live, mixed, other, fresh]) assert.equal(existsSync(kept), true, kept);
});
