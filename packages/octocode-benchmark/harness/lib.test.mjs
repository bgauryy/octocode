import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { spawn, spawnSync } from 'node:child_process';
import { HARNESS, HarnessError, REPO, checkManifest, checkPins, codePoints, expandIds, fill, loadManifest, pool, questionText, realGh, removeTree, seeded, sessionEnv, shuffled, stopSessionProcesses, wrapperBin } from './lib.mjs';
import { roundIn, scratch } from './testing.mjs';

test('expandIds expands ranges, lists and "all"', () => {
  assert.deepEqual(expandIds('Q1-Q3'), ['Q1', 'Q2', 'Q3']);
  assert.deepEqual(expandIds('W9-10,Q2'), ['W9', 'W10', 'Q2']);
  assert.deepEqual(expandIds('all', ['A', 'B']), ['A', 'B']);
  assert.throws(() => expandIds('all'), HarnessError);
  assert.throws(() => expandIds('Q5-Q1'), HarnessError);
});

test('a session env names no folder of this repository and no Octocode, GitHub or host setting', () => {
  const outside = path.join(path.dirname(REPO), 'elsewhere');
  const base = {
    HOME: '/home/u',
    PWD: REPO,
    OLDPWD: path.join(REPO, 'packages'),
    IDE_WORKSPACE_PATH: REPO,
    PATH: [path.join(REPO, 'node_modules', '.bin'), '/usr/bin', outside].join(path.delimiter),
    OCTOCODE_HOME: '/x',
    GITHUB_TOKEN: 't',
    CLAUDECODE: '1',
  };
  const env = sessionEnv(base);
  assert.deepEqual(Object.keys(env).toSorted(), ['HOME', 'PATH']);
  assert.deepEqual(env.PATH.split(path.delimiter), ['/usr/bin', outside]);
  assert.ok(Object.values(env).every(value => !value.includes(REPO)));
});

test('"scratch" moves session homes and configs out of the repository', () => {
  const base = { round: 'r', neutralCwd: '~/n', arms: { a: { kind: 'shell', instruction: 'x' } }, sets: { s: { questions: 'q', ids: 'Q1', arms: { a: 'all' } } } };
  assert.equal(checkManifest(base).scratch, path.join(REPO, '.octocode', 'tmp', 'r'));
  assert.equal(checkManifest({ ...base, scratch: '/bench/scratch' }).scratch, '/bench/scratch');
  assert.throws(() => checkManifest({ ...base, scratch: '' }), /"scratch"/);
});

test('codePoints counts a character outside the BMP once', () => {
  const text = 'a😀b';
  assert.equal(codePoints(text), [...text].length);
  assert.notEqual(codePoints(text), text.length);
});

test('a manifest is refused when an arm names an undefined pin, or a set an undefined arm', () => {
  const base = { round: 'r', neutralCwd: '~/n', arms: { a: { kind: 'shell', instruction: 'x' } }, sets: { s: { questions: 'q', ids: 'Q1', arms: { a: 'all' } } } };
  assert.equal(checkManifest(base).sets.s.arms.a.has('Q1'), true);
  assert.throws(() => checkManifest({ ...base, arms: { a: { kind: 'mcp', instruction: 'x', server: { command: 'node' }, pin: 'missing' } } }), /pin "missing"/);
  assert.throws(() => checkManifest({ ...base, sets: { s: { questions: 'q', ids: 'Q1', arms: { other: 'all' } } } }), /arm "other"/);
  assert.throws(() => checkManifest({ ...base, passes: 2, passDir: 'flat' }), /passDir/);
  assert.throws(() => checkManifest({ ...base, sets: { s: { questions: 'q', ids: 'Q1', arms: { a: 'Q2' } } } }), /outside the set/);
});

test('checkPins refuses a binary whose SHA-256 is not the recorded one', () => {
  const { dir, cleanup } = scratch('pins');
  try {
    const file = path.join(dir, 'bin');
    fs.writeFileSync(file, 'one build');
    const manifest = roundIn(dir, { extra: { pins: { p: { path: file, sha256: 'a'.repeat(64) } } } });
    assert.throws(() => checkPins(manifest), /has SHA-256/);
  } finally {
    cleanup();
  }
});

test('fill gives each arm its own pin and refuses a placeholder with no value', () => {
  const { dir, cleanup } = scratch('fill');
  try {
    const manifest = roundIn(dir, { extra: { pins: { base: { path: path.join(dir, 'base'), sha256: 'a'.repeat(64) }, cand: { path: path.join(dir, 'cand'), sha256: 'b'.repeat(64) } } } });
    assert.equal(fill('{pin}', manifest, { pin: manifest.pins.cand.path }), manifest.pins.cand.path);
    assert.equal(fill({ a: ['{pin:base}'] }, manifest).a[0], manifest.pins.base.path);
    assert.throws(() => fill('{home}', manifest), HarnessError);
    assert.throws(() => fill('{pin}', manifest), HarnessError);
  } finally {
    cleanup();
  }
});

test('questionText keeps the question and drops the sections after it', () => {
  const { dir, cleanup } = scratch('question');
  try {
    const manifest = roundIn(dir);
    const text = questionText(path.join(manifest.sets.s.dir, 'Q1.md'), { clones: '/clones' });
    assert.match(text, /What is Q1\?/);
    assert.doesNotMatch(text, /hidden from runners/);
  } finally {
    cleanup();
  }
});

test('a seed fixes the sequence; another seed changes it', () => {
  const draw = seed => Array.from({ length: 8 }, seeded(seed));
  assert.deepEqual(draw('s'), draw('s'));
  assert.notDeepEqual(draw('s'), draw('t'));
  const items = Array.from({ length: 20 }, (_, i) => i);
  assert.deepEqual(shuffled(items, seeded(1)).toSorted((a, b) => a - b), items);
});

test('pool starts items in order and never runs more than the limit at once', async () => {
  let running = 0;
  let peak = 0;
  const started = [];
  await pool(Array.from({ length: 9 }, (_, i) => i), 3, async item => {
    started.push(item);
    running += 1;
    peak = Math.max(peak, running);
    await new Promise(resolve => setTimeout(resolve, 2));
    running -= 1;
  });
  assert.deepEqual(started, started.toSorted((a, b) => a - b));
  assert.ok(peak <= 3);
});

test('removeTree removes a tree whose directories are read-only (a Go module cache)', () => {
  const { dir, cleanup } = scratch('readonly');
  try {
    const cache = path.join(dir, 'home', 'go', 'pkg', 'mod', 'example.com@v1');
    fs.mkdirSync(cache, { recursive: true });
    fs.writeFileSync(path.join(cache, 'a.go'), 'package a');
    fs.chmodSync(path.join(cache, 'a.go'), 0o444);
    fs.chmodSync(cache, 0o555);
    fs.chmodSync(path.dirname(cache), 0o555);
    removeTree(path.join(dir, 'home'));
    assert.equal(fs.existsSync(path.join(dir, 'home')), false);
  } finally {
    cleanup();
  }
});

test('the gh wrapper is a runnable copy beside its own package.json, and realGh skips it on PATH', () => {
  const { dir, cleanup } = scratch('wrapper-bin');
  try {
    const bin = wrapperBin({ scratch: dir });
    const gh = path.join(bin, 'gh');
    assert.equal(fs.lstatSync(gh).isSymbolicLink(), false);
    assert.deepEqual(fs.readFileSync(gh), fs.readFileSync(path.join(HARNESS, 'gh-readonly')));
    assert.deepEqual(JSON.parse(fs.readFileSync(path.join(bin, 'package.json'), 'utf8')), { type: 'module' });
    const real = path.join(dir, 'real', 'gh');
    fs.mkdirSync(path.dirname(real));
    fs.writeFileSync(real, '#!/bin/sh\necho real\n');
    fs.chmodSync(real, 0o755);
    assert.equal(realGh({ PATH: [bin, path.dirname(real)].join(path.delimiter) }), real);
    const refused = spawnSync(gh, ['repo', 'delete', 'o/r'], { encoding: 'utf8', env: { ...process.env, BENCH_GH_REAL: real } });
    assert.notEqual(refused.status, 0);
    assert.match(refused.stderr, /refused/);
    const read = spawnSync(gh, ['api', 'repos/o/r'], { encoding: 'utf8', env: { ...process.env, BENCH_GH_REAL: real } });
    assert.equal(read.stdout, 'real\n');
  } finally {
    cleanup();
  }
});

test('a session\'s leftovers under its own HOME are stopped, and only they', async () => {
  // v20's daemon idles for minutes after its session and its language servers keep writing under the session's
  // HOME: removing that folder under a live writer failed a round (2026-12-02, ENOTEMPTY).
  const { dir, cleanup } = scratch('leftovers');
  const keep = ['-e', 'setInterval(() => {}, 1000)'];
  const mine = spawn(process.execPath, keep, { env: { ...process.env, HOME: path.join(dir, 'home') }, stdio: 'ignore', detached: true });
  const other = spawn(process.execPath, keep, { env: { ...process.env, HOME: path.join(dir, 'home-other') }, stdio: 'ignore', detached: true });
  await Promise.all([mine, other].map(child => new Promise(resolve => child.once('spawn', resolve))));
  const alive = pid => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  try {
    const stopped = await stopSessionProcesses({ HOME: path.join(dir, 'home') });
    assert.deepEqual(stopped, [mine.pid]);
    assert.equal(alive(mine.pid), false);
    assert.equal(alive(other.pid), true);
    assert.deepEqual(await stopSessionProcesses({ HOME: path.join(dir, 'home') }), []);
  } finally {
    for (const child of [mine, other]) if (alive(child.pid)) process.kill(child.pid, 'SIGKILL');
    cleanup();
  }
});
