import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import test from 'node:test';

// The MCP server takes only flags, so a first argument that is a word is a CLI command, as with `/cli <command>`.
const bin = fileURLToPath(
  new URL('../../bin/octocode-browser-tools.mjs', import.meta.url)
);
const run = args =>
  spawnSync(process.execPath, [bin, ...args], {
    encoding: 'utf8',
    timeout: 20000,
    input: '',
  });

test('a command word runs the CLI command, the same as with /cli', () => {
  for (const args of [
    ['wait', '--help'],
    ['help', 'wait'],
  ]) {
    const bare = run(args);
    const prefixed = run(['/cli', ...args]);
    assert.equal(bare.status, 0, bare.stderr);
    assert.equal(bare.stdout, prefixed.stdout);
    assert.match(bare.stdout, /wait.*--ms/s);
  }
});

test('an unknown command word is refused by the CLI, not answered with the MCP usage', () => {
  const r = run(['nosuch']);
  assert.equal(r.status, 2);
  assert.match(r.stderr + r.stdout, /Unknown command: nosuch/);
  assert.doesNotMatch(
    r.stderr + r.stdout,
    /Usage: octocode-browser-tools --mcp/
  );
});

test('flags still start the MCP server and a bad flag gets the MCP usage', () => {
  const r = run(['--preset', 'nosuch']);
  assert.notEqual(r.status, 0);
  assert.match(r.stderr, /Usage: octocode-browser-tools --mcp/);
});
