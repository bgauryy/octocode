import {test} from 'node:test';
import assert from 'node:assert/strict';
import {existsSync} from 'node:fs';
import {join} from 'node:path';
import {binary, root, spawnSync, tempWorkspace} from './helpers.ts';

test('message hook previews report absent guard separately from consumable host configuration', t => {
  const workspace = tempWorkspace(t, 'guard-capabilities-'), database = join(workspace, 'db.sqlite');
  for (const vendor of ['grok', 'cursor', 'claude', 'codex', 'octocode', 'antigravity']) {
    const result = spawnSync(binary, ['host-config', '--vendor', vendor, '--workspace', workspace, '--database', database], {encoding: 'utf8'});
    assert.equal(result.status, 0, result.stderr);
    const config = JSON.parse(result.stdout), guard = JSON.parse(result.stderr);
    const hooksContainer = vendor === 'antigravity' ? config['octocode-agents-communication'] : config.hooks;
    assert.match(JSON.stringify(hooksContainer), /host-hook/, 'every preview wires the host-hook command');
    assert.equal(config.leaseGuard, undefined, 'No unsupported keys leak into native host settings');
    assert.equal(guard.type, 'leaseGuard');
    assert.equal(guard.vendor, vendor);
    assert.equal(guard.configured, false);
    assert.equal(guard.advisory, true);
    assert.deepEqual(guard.supportedOperations, []);
    assert.match(guard.reason, vendor === 'claude' ? /separate Claude guard/ : vendor === 'antigravity' ? /separate Antigravity guard/ : /no bundled edit guard/i);
  }
  const unsupported = spawnSync(binary, ['host-config', '--vendor', 'unsupported', '--workspace', workspace, '--database', database], {encoding: 'utf8'});
  assert.notEqual(unsupported.status, 0, 'An unsupported messaging hook vendor must fail clearly');
  assert.equal(unsupported.stdout, '');
  assert.equal(existsSync(database), false);
});

test('Claude guard preview advertises only structured operations and does not claim installation', {skip: process.platform === 'win32'}, t => {
  const workspace = tempWorkspace(t, 'claude-capabilities-'), database = join(workspace, 'db.sqlite');
  const result = spawnSync(process.execPath, [join(root, 'dist/hosts/claude-lease-guard.js'), '--config',
    '--binary', binary, '--workspace', workspace, '--database', database, '--session', 'db-id', '--host-session', 'host-id'], {encoding: 'utf8'});
  assert.equal(result.status, 0, result.stderr);
  const config = JSON.parse(result.stdout), guard = JSON.parse(result.stderr);
  assert.equal(config.hooks.PreToolUse[0].matcher, '^(Write|Edit|MultiEdit|NotebookEdit)$');
  assert.deepEqual(guard.supportedOperations, ['Write', 'Edit', 'MultiEdit', 'NotebookEdit']);
  assert.equal(guard.configured, false);
  assert.equal(guard.advisory, true);
  assert.match(guard.reason, /Preview only/);
  assert.equal(existsSync(database), false);
});

test('Antigravity guard preview advertises only structured operations and does not claim installation', {skip: process.platform === 'win32'}, t => {
  const workspace = tempWorkspace(t, 'antigravity-capabilities-'), database = join(workspace, 'db.sqlite');
  const result = spawnSync(process.execPath, [join(root, 'dist/hosts/antigravity-lease-guard.js'), '--config',
    '--binary', binary, '--workspace', workspace, '--database', database, '--session', 'db-id', '--host-session', 'host-id'], {encoding: 'utf8'});
  assert.equal(result.status, 0, result.stderr);
  const config = JSON.parse(result.stdout), guard = JSON.parse(result.stderr);
  assert.equal(config['octocode-agents-communication-guard'].PreToolUse[0].matcher, '^(write_file|edit_file)$');
  assert.deepEqual(guard.supportedOperations, ['write_file', 'edit_file']);
  assert.equal(guard.vendor, 'antigravity');
  assert.equal(guard.configured, false);
  assert.equal(guard.advisory, true);
  assert.match(guard.reason, /Preview only/);
  assert.equal(existsSync(database), false);
});
