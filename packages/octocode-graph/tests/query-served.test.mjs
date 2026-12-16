// `octocode-graph query` on a run its live viewer serves: the server answers from the graph it holds; with no live
// server, the graph is read here. Either way the answer warns of graph files changed since it was written.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdirSync, utimesSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { promisify } from 'node:util';
import test from 'node:test';
import { tempDir } from './test-tmp.mjs';

const run = promisify(execFile);
const query = (dir, text, json = true) =>
  run(process.execPath, ['--input-type=module', '-e', `import { main } from ${JSON.stringify(new URL('../src/runtime/query.ts', import.meta.url).href)}; await main(${JSON.stringify([dir, text, ...(json ? ['--json'] : [])])});`], { encoding: 'utf8' });

function graphDir() {
  const dir = tempDir('graph-served-');
  // The graph's one file does not exist under its root: it counts as changed since the graph was written.
  writeFileSync(join(dir, 'data.json'), JSON.stringify({ section: join(dir, 'src'), files: [{ id: 'a.ts', label: 'a.ts' }], imports: [], symbols: [], calls: [] }));
  return dir;
}

test('a served run is answered by its viewer; a run whose viewer is gone is answered from the graph here', async (t) => {
  const dir = graphDir();
  const asked = [];
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (d) => (body += d)).on('end', () => {
      asked.push({ url: req.url, body: JSON.parse(body) });
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify({ ok: true, op: 'search', summary: 'answered by the viewer', rows: [], nodes: [], edges: [] }));
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => server.close());
  const { port } = server.address();
  writeFileSync(join(dir, 'server.json'), JSON.stringify({ url: `http://127.0.0.1:${port}/`, token: 'tok', port, pid: process.pid, out: dir, root: null }));
  const served = JSON.parse((await query(dir, 'search a')).stdout);
  assert.equal(served.summary, 'answered by the viewer');
  assert.deepEqual(asked.map((a) => [a.url, a.body.query]), [['/query?t=tok', 'search a']]);

  // A server.json whose process is gone names no server: the graph is read here, with the stale warning.
  writeFileSync(join(dir, 'server.json'), JSON.stringify({ url: `http://127.0.0.1:${port}/`, token: 'tok', port, pid: 2 ** 22 + 7, out: dir, root: null }));
  const local = JSON.parse((await query(dir, 'search a')).stdout);
  assert.notEqual(local.summary, 'answered by the viewer');
  assert.deepEqual(local.staleFiles, ['a.ts']);
  assert.match(local.warnings[0], /1 graph file changed or missing since this graph was written \(first: a\.ts\)/);
  assert.equal(asked.length, 1);
});

// A graph whose sources and their directories are older than the graph file: nothing on disk says it changed.
function quietGraph() {
  const dir = tempDir('graph-quiet-');
  const root = join(dir, 'root');
  mkdirSync(join(root, 'src'), { recursive: true });
  writeFileSync(join(root, 'src', 'a.ts'), 'export const a = 1;\n');
  writeFileSync(join(dir, 'data.json'), JSON.stringify({ section: root, files: [{ id: 'src/a.ts', label: 'a.ts' }], imports: [], symbols: [], calls: [] }));
  const now = Date.now() / 1000;
  for (const p of [join(root, 'src', 'a.ts'), join(root, 'src'), root]) utimesSync(p, now - 120, now - 120);
  utimesSync(join(dir, 'data.json'), now - 60, now - 60);
  return { dir, root };
}

test('the freshness line appears when disk shows a change since the build, not on every answer', async () => {
  const { dir, root } = quietGraph();
  // Nothing changed since the graph was written: the text carries no constant freshness line; JSON still states it.
  const quiet = (await query(dir, 'files src/a.ts', false)).stdout;
  assert.doesNotMatch(quiet, /freshness|refresh/i, quiet);
  const quietJson = JSON.parse((await query(dir, 'files src/a.ts')).stdout);
  assert.equal(quietJson.freshness.status, 'unverified');
  assert.match(quietJson.freshness.note, /query_graph refresh: true/);
  assert.equal(quietJson.changedDirs, undefined);
  // A file added beside a graph file changes its directory: the answer names it and the refresh route.
  writeFileSync(join(root, 'src', 'new.ts'), 'export const b = 2;\n');
  const added = (await query(dir, 'files src/a.ts', false)).stdout;
  assert.match(added, /warning: 1 directory holding graph files changed entries since this graph was written \(first: src\).*query_graph refresh: true/, added);
  const addedJson = JSON.parse((await query(dir, 'files src/a.ts')).stdout);
  assert.equal(addedJson.freshness.status, 'unverified');
  assert.deepEqual(addedJson.changedDirs, ['src']);
  assert.equal(addedJson.staleFiles, undefined);
});
