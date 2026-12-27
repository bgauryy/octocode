import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import {
  mkdirSync,
  mkdtempSync,
  writeFileSync,
  readFileSync,
  existsSync,
  rmSync,
  symlinkSync,
} from 'node:fs';

const cli = fileURLToPath(new URL('../brain.mjs', import.meta.url));
const note = {
  goal: 'Check a rollout',
  decision: 'Hold',
  evidence: 'Retry lost a row',
  limits: 'One case',
  next: 'Replay with two workers',
};

function workspace(t) {
  const base = resolve('.octocode/tmp/octocode-reasoning');
  mkdirSync(base, { recursive: true });
  const temp = mkdtempSync(resolve(base, 'brain-'));
  t.after(() => rmSync(temp, { recursive: true, force: true }));
  const root = resolve(temp, 'project');
  mkdirSync(root);
  const file = resolve(root, '.octocode/brain.mv');
  const put = (path, text) => writeFileSync(resolve(root, path), text);
  put('input.txt', 'v1');
  const run = (args, { input = note, code = 0, cwd = root } = {}) => {
    const result = spawnSync(process.execPath, [cli, ...args.split(' ')], {
      cwd,
      input: JSON.stringify(input),
      encoding: 'utf8',
    });
    assert.equal(result.status, code, result.stderr + result.stdout);
    return JSON.parse(result.stdout);
  };
  return { root, file, put, run };
}

test('cold resume reads just the requested topic and catches changed or missing inputs', t => {
  const { file, put, run } = workspace(t);
  assert.equal(run('read rollout').state, 'absent');
  assert.ok(!existsSync(file));
  const first = run(
    `save rollout ${run('read rollout input.txt').revision} input.txt`
  );
  const saved = run('read rollout');
  assert.equal(saved.state, 'unchanged');
  assert.equal(saved.note.next, note.next);
  assert.equal(saved.revision, first.revision);
  put('other.txt', 'test');
  run(`save other ${run('read other other.txt').revision} other.txt`, {
    input: { ...note, next: 'different' },
  });
  assert.ok(!JSON.stringify(run('read rollout')).includes('different'));
  put('input.txt', 'v2');
  assert.equal(run('read rollout').state, 'stale');
  assert.equal(run('read other').state, 'unchanged');
  rmSync(resolve(file, '../../input.txt'));
  assert.equal(run('read rollout').state, 'stale');
});

test('conflicts and concurrent writers cannot erase a newer note', t => {
  const { file, put, run } = workspace(t);
  const { revision } = run(
    `save rollout ${run('read rollout input.txt').revision} input.txt`
  );
  run(`save rollout ${revision} input.txt`, {
    input: { ...note, decision: 'Go' },
  });
  const before = readFileSync(file);
  assert.equal(
    run(`save rollout ${revision} input.txt`, { code: 1 }).error,
    'conflict'
  );
  put('.octocode/brain.mv.lock', 'busy');
  assert.equal(
    run(`save other ${run('read other input.txt').revision} input.txt`, {
      code: 1,
    }).error,
    'busy'
  );
  assert.deepEqual(readFileSync(file), before);
});

test('reject copied roots, malformed data and unrelated fields without rewriting them', t => {
  const { file, put, run } = workspace(t);
  assert.equal(
    run(`save rollout ${run('read rollout input.txt').revision} input.txt`, {
      input: { ...note, unrelated: 'hidden' },
      code: 2,
    }).error,
    'invalid'
  );
  run(`save rollout ${run('read rollout input.txt').revision} input.txt`);
  const second = workspace(t);
  mkdirSync(resolve(second.root, '.octocode'));
  second.put('.octocode/brain.mv', readFileSync(file));
  assert.equal(second.run('read rollout', { code: 1 }).error, 'scope');
  const token = run('read rollout').revision;
  put('.octocode/brain.mv', '{');
  assert.equal(
    run(`save rollout ${token} input.txt`, { code: 2 }).error,
    'invalid'
  );
  assert.equal(readFileSync(file, 'utf8'), '{');
});

test('reject parent paths and linked memory directories', t => {
  const { root, run } = workspace(t);
  assert.equal(
    run('read test ../project/input.txt', { code: 2 }).error,
    'invalid'
  );
  const outside = workspace(t);
  symlinkSync(outside.root, resolve(root, '.octocode'), 'junction');
  assert.equal(run('read test input.txt', { code: 1 }).error, 'unsafe-path');
  assert.ok(!existsSync(resolve(outside.root, 'brain.mv')));
});

test('a changed source invalidates an in-flight review even before another save', t => {
  const { run, put } = workspace(t);
  const { revision } = run(
    `save rollout ${run('read rollout input.txt').revision} input.txt`
  );
  put('input.txt', 'source changed during review');
  assert.equal(
    run(`save rollout ${revision} input.txt`, { code: 1 }).error,
    'conflict'
  );
  const fresh = run('read rollout');
  assert.equal(fresh.state, 'stale');
  run(`save rollout ${fresh.revision} input.txt`, {
    input: { ...note, next: 'Verify rollout' },
  });
  assert.equal(run('read rollout').state, 'unchanged');
});

test('pin sources before a first save or a change of evidence', t => {
  const { run, put, file } = workspace(t);
  const first = run('read rollout input.txt');
  put('input.txt', 'changed');
  assert.equal(
    run(`save rollout ${first.revision} input.txt`, { code: 1 }).error,
    'conflict'
  );
  assert.ok(!existsSync(file));
  run(`save rollout ${run('read rollout input.txt').revision} input.txt`);
  put('replacement', 'v1');
  const next = run('read rollout replacement');
  put('replacement', 'v2');
  assert.equal(
    run(`save rollout ${next.revision} replacement`, { code: 1 }).error,
    'conflict'
  );
  assert.deepEqual(Object.keys(run('read rollout').sources), ['input.txt']);
});
