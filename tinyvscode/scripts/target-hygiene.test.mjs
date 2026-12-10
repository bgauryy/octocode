import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { cargoProcesses, KEEP_DAYS, KEEP_HASHES, plan, prune } from './target-hygiene.mjs';

const DAY = 24 * 60 * 60 * 1000;
const NOW = Date.UTC(2026, 11, 10);

function fixture() {
  const root = fs.mkdtempSync(path.join(process.env.TARGET_HYGIENE_TMP ?? os.tmpdir(), 'tiny-hygiene-'));
  process.on('exit', () => fs.rmSync(root, { recursive: true, force: true }));
  const touch = (file, ageDays) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, 'x');
    const t = new Date(NOW - ageDays * DAY);
    fs.utimesSync(file, t, t);
  };
  return { root, touch };
}
const hash = n => n.toString(16).padStart(16, '0');

test('keeps the newest hashes per crate and deletes older ones past the cutoff', () => {
  const { root, touch } = fixture();
  const total = KEEP_HASHES + 3;
  for (let i = 0; i < total; i += 1) touch(path.join(root, 'debug/deps', `tinyeditor-${hash(i)}`), i * 2); // i=0 is today
  touch(path.join(root, 'debug/deps', `serde-${hash(99)}.rlib`), 30); // single hash: kept however old
  const doomed = plan(root, { now: NOW }).map(item => path.basename(item.file));
  const expected = [];
  for (let i = KEEP_HASHES; i < total; i += 1) if (i * 2 >= KEEP_DAYS) expected.push(`tinyeditor-${hash(i)}`);
  assert.deepEqual(doomed.sort(), expected.sort());
  assert.ok(!doomed.some(name => name.startsWith('serde')));
});

test('removes incremental/ and profile dirs unused past the cutoff, not the ones in use', () => {
  const { root, touch } = fixture();
  touch(path.join(root, 'debug/deps', `a-${hash(1)}`), 0);
  touch(path.join(root, 'debug/incremental/x/dep-graph.bin'), 0);
  touch(path.join(root, 'x86_64-pc-windows-msvc/release/deps', `a-${hash(2)}`), 30);
  const files = plan(root, { now: NOW }).map(item => path.relative(root, item.file));
  assert.ok(files.includes(path.join('debug', 'incremental')));
  assert.ok(files.includes(path.join('x86_64-pc-windows-msvc', 'release')));
  assert.ok(!files.includes('debug'));
});

test('dry run deletes nothing, a real run does, and a live cargo refuses', () => {
  const { root, touch } = fixture();
  touch(path.join(root, 'debug/incremental/x/f'), 0);
  touch(path.join(root, 'debug/deps', `a-${hash(1)}`), 0);
  const none = () => [];
  assert.equal(prune({ targetRoot: root, now: NOW, dryRun: true, processes: none }).items.length, 1);
  assert.ok(fs.existsSync(path.join(root, 'debug/incremental')));
  assert.ok(prune({ targetRoot: root, now: NOW, processes: () => [{ pid: 1, name: 'cargo' }] }).refused);
  assert.ok(fs.existsSync(path.join(root, 'debug/incremental')));
  prune({ targetRoot: root, now: NOW, processes: none });
  assert.ok(!fs.existsSync(path.join(root, 'debug/incremental')));
});

test('finds cargo-family processes only', () => {
  const found = cargoProcesses(' 10 /Users/a/.cargo/bin/cargo\n 11 /usr/bin/node\n 12 rustc\n');
  assert.deepEqual(found.map(p => p.pid), [10, 12]);
});
