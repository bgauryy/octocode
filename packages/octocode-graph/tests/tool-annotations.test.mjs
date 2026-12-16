// Every graph MCP tool is non-destructive (graphs are additive, replaceable snapshots); only diff_graph is read-only.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { octocodeCliOverride } from '../src/runtime/lib.ts';
import { tempDir } from './test-tmp.mjs';

const mcpCommand = fileURLToPath(new URL('../src/runtime/commands/mcp.ts', import.meta.url));

test('tools/list: no graph tool is destructive; diff_graph alone is read-only', { timeout: 20000 }, async () => {
  const child = spawn(process.execPath, [mcpCommand], {
    cwd: tempDir('graph-annotations-'),
    env: { ...process.env, GRAPH_VIEW_NO_OPEN: '1' },
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  try {
    const reply = new Promise(ok => createInterface({ input: child.stdout }).on('line', line => {
      const message = JSON.parse(line);
      if (message.id === 1) ok(message);
    }));
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} })}\n`);
    const tools = (await reply).result.tools;
    assert.deepEqual(
      tools.map(tool => tool.name).sort(),
      ['build_graph', 'check_graph', 'diff_graph', 'link_graph', 'query_graph', 'refresh_graph']
    );
    for (const tool of tools) {
      assert.equal(tool.annotations.destructiveHint, false, `${tool.name} destructiveHint`);
      assert.equal(tool.annotations.readOnlyHint, tool.name === 'diff_graph', `${tool.name} readOnlyHint`);
    }
  } finally {
    child.kill();
  }
});

test('OCTOCODE_CLI naming the coding-agent bundle is ignored only inside the coding agent', () => {
  const bundle = '/opt/octocodecode/packages/coding-agent/dist/bundle/cli.js';
  assert.equal(octocodeCliOverride({ OCTOCODE_CODING_AGENT: 'true', OCTOCODE_CLI: bundle }), undefined);
  assert.equal(octocodeCliOverride({ OCTOCODE_CODING_AGENT: 'true', OCTOCODE_CLI: '/tmp/custom-octocode-mcp' }), '/tmp/custom-octocode-mcp');
  assert.equal(octocodeCliOverride({ OCTOCODE_CLI: bundle }), bundle);
  assert.equal(octocodeCliOverride({ OCTOCODE_CODING_AGENT: 'true' }), undefined);
});
