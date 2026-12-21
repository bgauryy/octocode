// Assembly labels are call targets: the graph keeps them as symbols. A query of a path no graph names says how to build one.
import assert from 'node:assert/strict';
import test from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { symbolRows } from '../src/runtime/section.ts';
import { graphPath } from '../src/runtime/query.ts';

test('assembly labels stay in the build symbols', () => {
  const rows = [
    { id: 'a.s#greet', path: 'a.s', symbolName: 'greet', kind: 'label', line: 2, endLine: 2, exported: true },
    { id: 'main.s#main', path: 'main.s', symbolName: 'main', kind: 'label', line: 2, endLine: 2, exported: true },
  ];
  const { symbols, declarations } = symbolRows(rows, new Set(['a.s', 'main.s']), []);
  assert.equal(declarations.length, rows.length);
  assert.deepEqual(symbols.map(s => s.id).sort(), rows.map(r => r.id).sort());
});

test('a path that names nothing says how to build a graph', () => {
  assert.throws(() => graphPath('/nonexistent/octocode-graph-hint'), /build one with .*octocode-graph build \/nonexistent\/octocode-graph-hint/);
});

test('a closed stdout ends the CLI quietly', () => {
  const bin = fileURLToPath(new URL('../bin/octocode-graph.mjs', import.meta.url));
  const r = spawnSync('sh', ['-c', 'node "$0" --help | head -c 1 >/dev/null', bin], { encoding: 'utf8' });
  assert.equal(r.stderr, '');
});
