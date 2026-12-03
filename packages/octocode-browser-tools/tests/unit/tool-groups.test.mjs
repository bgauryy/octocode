import test from 'node:test';
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import * as runtime from '../../dist/runtime.js';
import { chromeCommands } from '../../dist/engine/chrome-contract.mjs';
import { connectStdio } from '../fixtures/mcp-client.mjs';

const bin = resolve(
  import.meta.dirname,
  '../../bin/octocode-browser-tools.mjs'
);

test('runtime exports one unified spec with zero presets or opt-in tool groups', () => {
  for (const removed of ['presets', 'toolGroups', 'withTools'])
    assert.equal(Object.hasOwn(runtime, removed), false, removed);
  assert.deepEqual(
    runtime.spec.commands.map(c => c.name),
    Object.keys(chromeCommands)
  );
});

test('--preset and --tools flags fail fast with unified MCP usage', () => {
  for (const args of [
    ['--mcp', '--preset', 'slim'],
    ['--mcp', '--tools', 'flows'],
  ]) {
    const run = spawnSync(process.execPath, [bin, ...args], {
      encoding: 'utf8',
    });
    assert.notEqual(run.status, 0);
    assert.match(run.stderr, /Usage: octocode-browser-tools --mcp/);
  }
});

test('MCP tools/list and schema.command.enum match the unified spec 1:1', async () => {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    const { tools } = await client.listTools();
    const expected = runtime.spec.commands.map(c => c.name).sort();
    assert.deepEqual(tools.map(t => t.name).sort(), expected);
    const schema = tools.find(t => t.name === 'schema');
    assert.deepEqual(
      [...schema.inputSchema.properties.command.enum].sort(),
      expected
    );
  } finally {
    await client.close();
  }
});
