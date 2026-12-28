import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { tempDir } from './test-tmp.mjs';

// The fake CLI answers `lsp-server status` with one available and one missing route; the checked directory holds
// only the languages it names.
test('preflight <dir> reports a language server per language present and lists missing ones in todo', () => {
  const root = tempDir('graph-preflight-');
  const project = join(root, 'project');
  mkdirSync(project);
  writeFileSync(join(project, 'a.py'), 'x = 1\n');
  writeFileSync(join(project, 'b.cs'), 'class B {}\n');
  writeFileSync(join(project, 'c.rs'), 'fn c() {}\n');
  const script = join(root, 'fake.mjs');
  const routes = [
    { extension: '.py', available: true, server: { command: 'pyright', languageId: 'python' } },
    { extension: '.cs', available: false, server: { command: 'csharp-ls', languageId: 'csharp' } },
    { extension: '.go', available: false, server: { command: 'gopls', languageId: 'go' } },
  ];
  writeFileSync(script, `const a = process.argv.slice(2);
if (a[0] === 'lsp-server') console.log(JSON.stringify({ routes: ${JSON.stringify(routes)} }));
else if (a[0] === 'structureSearch') console.log(JSON.stringify({ results: [{ index: 0, data: {} }] }));
else console.log('{}');
`);
  const run = spawnSync(
    process.execPath,
    [new URL('../src/runtime/commands/preflight.ts', import.meta.url).pathname, project, '--json'],
    { encoding: 'utf8', env: { ...process.env, OCTOCODE_CLI: `${process.execPath} ${script}`, OCTOCODE_GRAPH_STDIO: '0' } }
  );
  const out = JSON.parse(run.stdout);
  assert.match(out.layers['lsp:python'], /^ok/);
  assert.match(out.layers['lsp:csharp'], /^missing/);
  // Rust has no route in the fake and Go is absent from the directory: neither is reported.
  assert.equal(out.layers['lsp:go'], undefined);
  assert.deepEqual(out.todo.filter(t => t.layer.startsWith('lsp:')).map(t => t.layer), ['lsp:csharp']);
});
