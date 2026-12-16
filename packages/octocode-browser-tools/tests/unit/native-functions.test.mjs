import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, rmSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';
import * as runtimeSurface from '../../dist/runtime.js';
import { chrome, call, closeChrome } from '../../dist/runtime.js';
import { chromeCommands } from '../../dist/engine/chrome-contract.mjs';

const root = join(import.meta.dirname, '../..');

test('every command is a native function, named exactly as in MCP and /cli', () => {
  assert.deepEqual(
    Object.keys(chrome).sort(),
    Object.keys(chromeCommands).sort()
  );
  for (const fn of Object.values(chrome)) assert.equal(typeof fn, 'function');
  assert.equal(typeof chrome.helper, 'function');
  assert.equal(typeof chrome.tabs, 'function');
  assert.equal(typeof chrome.wait, 'function');
  assert.equal(chrome.group, undefined);
  assert.equal(chrome['har-pager'], undefined);
});

test('a native call validates input with the command schema and runs the engine', async () => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-native-'));
  const previous = process.cwd();
  process.chdir(cwd);
  try {
    await assert.rejects(() => call('tabs', { extra: true }));
    await assert.rejects(() => call('helper', { name: 'cookies' }));
    const timer = await chrome.wait({ ms: 10 });
    assert.equal(timer.ok, true);
    assert.equal(timer.data.waitedMs, 10);
    // A helper runs through the gateway: its usage is the reply.
    const usage = await chrome.helper({ name: 'prune', args: ['--help'] });
    assert.equal(usage.ok, true);
    const reply = await chrome.schema({});
    assert.equal(reply.ok, true);
  } finally {
    closeChrome();
    process.chdir(previous);
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('the package exports MCP, native functions and every skill file', () => {
  const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
  assert.deepEqual(pkg.exports['.'], {
    types: './dist/mcp.d.ts',
    default: './dist/mcp.js',
  });
  assert.deepEqual(pkg.exports['./runtime'], {
    types: './dist/runtime.d.ts',
    default: './dist/runtime.js',
  });
  assert.ok(existsSync(join(root, 'dist/mcp.d.ts')));
  assert.ok(existsSync(join(root, 'dist/runtime.d.ts')));
  assert.equal(existsSync(join(root, 'dist/contract.js')), false);
  assert.equal(pkg.exports['./skills/*'], './skills/*');
  const resolved = createRequire(join(root, 'package.json')).resolve(
    '@octocodeai/octocode-browser-tools/skills/octocode-browser-tools/SKILL.md'
  );
  assert.ok(existsSync(resolved));
  assert.equal(Object.hasOwn(runtimeSurface, 'connectStdio'), false);
  assert.equal(Object.hasOwn(runtimeSurface, 'cliFromMcp'), false);
  assert.equal(
    readFileSync(join(root, 'dist/runtime.js'), 'utf8').includes(
      'StdioClientTransport'
    ),
    false
  );
});
