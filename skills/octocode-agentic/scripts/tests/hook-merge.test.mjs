import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { mergeHooks } from '../hook-merge.mjs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const script = new URL('../hook-merge.mjs', import.meta.url).pathname;
const run = (args, input) => spawnSync(process.execPath, [script, ...args], { encoding: 'utf8', input });
const handler = (command) => ({ type: 'command', command, timeout: 10 });
const nested = (command) => ({ hooks: { SessionStart: [{ hooks: [handler(command)] }], PostToolUse: [{ hooks: [handler(command)] }] } });

test('replacing a named group preserves disabled state and other groups', () => {
  const old = { enabled: false, PreInvocation: [handler('comm host-hook old')] };
  const settings = { active: old, unrelated: old, empty: { enabled: false } };
  const fresh = { PreInvocation: [handler('comm host-hook new')] };
  const result = mergeHooks(settings, { active: fresh }, 'comm host-hook');
  assert.deepEqual(result.settings, { ...settings, active: { ...fresh, enabled: false } });
  assert.equal(result.removed, 1);
});

test('an installed handler beside another command runs once per matching group', () => {
  const group = { hooks: [handler('log'), handler('comm')] };
  const add = nested('comm');
  const settings = { hooks: { SessionStart: [group], PostToolUse: [{ ...group, matcher: 'Edit' }] } };
  const result = mergeHooks(settings, add);
  assert.deepEqual(result.settings.hooks.SessionStart, [group]);
  assert.deepEqual(result.settings.hooks.PostToolUse, [...settings.hooks.PostToolUse, ...add.hooks.PostToolUse]);
  assert.equal(result.skipped, 1);
  assert.equal(result.added, 1);
});

test('a symlink is never silently replaced', { skip: process.platform === 'win32' }, t => {
  const dir = mkdtempSync(join(tmpdir(), 'hook-merge-link-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, 'hooks.json');
  const target = join(dir, 'source.json');
  writeFileSync(target, '{}');
  symlinkSync(target, file);
  const result = run(['--file', file, '--add', '-'], JSON.stringify(nested('comm')));
  assert.equal(result.status, 2);
  assert.equal(readFileSync(file, 'utf8'), '{}');
  assert.equal(readFileSync(target, 'utf8'), '{}');
});

test('merge keeps unrelated settings and handlers, and a rerun changes nothing', () => {
  const dir = mkdtempSync(join(tmpdir(), 'hook-merge-'));
  try {
    const file = join(dir, 'settings.local.json');
    const existing = { permissions: { allow: ['Bash(ls)'] }, hooks: { PostToolUse: [{ matcher: 'Edit', hooks: [handler('lint')] }] } };
    writeFileSync(file, `${JSON.stringify(existing, null, 2)}\n`, { mode: 0o600 });
    const add = join(dir, 'add.json');
    writeFileSync(add, JSON.stringify(nested('comm host-hook --db new')));
    const first = run(['--file', file, '--add', add]);
    assert.equal(first.status, 0, first.stdout);
    if (process.platform !== 'win32') assert.equal(statSync(file).mode & 0o777, 0o600);
    assert.deepEqual(JSON.parse(first.stdout), { ok: true, file, written: true, dryRun: false, added: 2, skipped: 0, removed: 0, events: ['SessionStart', 'PostToolUse'] });
    const merged = JSON.parse(readFileSync(file, 'utf8'));
    assert.deepEqual(merged.permissions, existing.permissions);
    assert.deepEqual(merged.hooks.PostToolUse[0], existing.hooks.PostToolUse[0]);
    assert.equal(merged.hooks.PostToolUse.length, 2);
    const before = readFileSync(file, 'utf8');
    const again = JSON.parse(run(['--file', file, '--add', add]).stdout);
    assert.equal(again.written, false);
    assert.equal(again.skipped, 2);
    assert.equal(readFileSync(file, 'utf8'), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('--replace drops only matching obsolete handlers and --dry-run writes nothing', () => {
  const dir = mkdtempSync(join(tmpdir(), 'hook-merge-'));
  try {
    const file = join(dir, 'hooks.json');
    const old = nested('comm host-hook --db old');
    old.hooks.Stop = [{ hooks: [handler('node dist/communication.js host-hook'), handler('notify')] }];
    writeFileSync(file, JSON.stringify(old));
    const preview = run(
      ['--file', file, '--add', '-', '--replace', 'comm host-hook', '--replace', 'communication.js host-hook', '--dry-run'],
      JSON.stringify(nested('comm host-hook --db new')),
    );
    assert.equal(preview.status, 0, preview.stdout);
    const body = JSON.parse(preview.stdout);
    assert.equal(body.written, false);
    assert.equal(body.removed, 3);
    assert.deepEqual(body.settings.hooks.Stop, [{ hooks: [handler('notify')] }]);
    assert.deepEqual(body.settings.hooks.SessionStart, nested('comm host-hook --db new').hooks.SessionStart);
    assert.deepEqual(JSON.parse(readFileSync(file, 'utf8')), old);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('flat event arrays keep their version; conflicts and bad input leave the file alone', () => {
  const dir = mkdtempSync(join(tmpdir(), 'hook-merge-'));
  try {
    const file = join(dir, '.cursor', 'hooks.json');
    const add = join(dir, 'add.json');
    writeFileSync(add, JSON.stringify({ version: 1, hooks: { sessionStart: [handler('comm')] } }));
    const created = run(['--file', file, '--add', add]);
    assert.equal(created.status, 0, created.stdout);
    assert.deepEqual(JSON.parse(readFileSync(file, 'utf8')), { version: 1, hooks: { sessionStart: [handler('comm')] } });
    writeFileSync(add, JSON.stringify({ version: 2, hooks: { sessionStart: [handler('comm')] } }));
    const conflict = run(['--file', file, '--add', add]);
    assert.equal(conflict.status, 1);
    assert.equal(JSON.parse(conflict.stdout).error.code, 'versionConflict');
    writeFileSync(add, JSON.stringify({ hooks: { sessionStart: 'not an array' } }));
    assert.equal(run(['--file', file, '--add', add]).status, 2);
    assert.equal(run(['--file', join(dir, 'other.json'), '--add', add, '--replace', '']).status, 2);
    assert.equal(existsSync(join(dir, 'other.json')), false);
    assert.deepEqual(JSON.parse(readFileSync(file, 'utf8')).version, 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('Antigravity named hook groups merge alongside unrelated groups, skip duplicates, and support --replace', () => {
  const dir = mkdtempSync(join(tmpdir(), 'hook-merge-agy-'));
  try {
    const file = join(dir, '.agents', 'hooks.json');
    const existing = {
      'bay-enforcer': {
        PreToolUse: [{ matcher: '', hooks: [handler('bay pre')] }],
        PreInvocation: [handler('bay invoke')],
      },
      'octocode-agents-communication': {
        SessionStart: [handler('comm host-hook --vendor antigravity --db old')],
        PreInvocation: [handler('comm host-hook --vendor antigravity --db old')],
      },
    };
    writeFileSync(join(dir, 'existing.json'), `${JSON.stringify(existing, null, 2)}\n`);
    const fresh = {
      'octocode-agents-communication': {
        SessionStart: [handler('comm host-hook --vendor antigravity --db new')],
        PreInvocation: [handler('comm host-hook --vendor antigravity --db new')],
        PostToolUse: [{ matcher: '', hooks: [handler('comm host-hook --vendor antigravity --db new')] }],
      },
    };
    mkdirSync(join(dir, '.agents'), { recursive: true });
    writeFileSync(file, `${JSON.stringify(existing, null, 2)}\n`);
    const mergedRun = run(['--file', file, '--add', '-', '--replace', 'comm host-hook'], JSON.stringify(fresh));
    assert.equal(mergedRun.status, 0, mergedRun.stdout + mergedRun.stderr);
    const report = JSON.parse(mergedRun.stdout);
    assert.equal(report.written, true);
    assert.equal(report.removed, 2);
    assert.equal(report.added, 3);
    const merged = JSON.parse(readFileSync(file, 'utf8'));
    assert.deepEqual(merged['bay-enforcer'], existing['bay-enforcer']);
    assert.deepEqual(merged['octocode-agents-communication'], fresh['octocode-agents-communication']);

    const rerun = JSON.parse(run(['--file', file, '--add', '-'], JSON.stringify(fresh)).stdout);
    assert.equal(rerun.written, false);
    assert.equal(rerun.skipped, 3);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
