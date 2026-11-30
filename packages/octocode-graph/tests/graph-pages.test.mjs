import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readdirSync, readFileSync, readlinkSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { RESPONSE_CHARS, readGraph, scopePaths } from '../src/runtime/graph-pages.ts';
import { requireCompleteToolResponse } from '../src/runtime/lib.ts';
import { tempDir, fakeCatalog } from './test-tmp.mjs';

// Builds register their result in the per-user graph registry: keep it in a temp home, never the real one.
const HOME = tempDir('graph-home-');

// A graphQuery response as the CLI prints it: one result row whose data carries the page and its continuations.
const response = (data) => ({ results: [{ index: 0, data: { graph: { id: 'snapshot' }, ...data } }] });
const more = (cursor) => ({ kind: 'continue', tool: 'graphQuery', input: { cursor } });
// A fake CLI that answers a fresh query with `first` and each continuation cursor from `pages`.
// The runtime serves a row's page walk as the reply's one `next` (it continues every unfinished row): a fixture
// that writes the walk on its row (`next.nextPage`) is served the same way.
const served = (page) => {
  if (!page || page.next || !Array.isArray(page.results)) return page;
  const out = structuredClone(page);
  for (const result of out.results) {
    const walk = result?.data?.next?.nextPage;
    if (!walk) continue;
    delete result.data.next.nextPage;
    if (!Object.keys(result.data.next).length) delete result.data.next;
    out.next ??= walk;
  }
  return out;
};
const fake = (first, pages, received = []) => async (tool, input) => {
  received.push({ tool, input });
  return served(input.cursor ? pages[input.cursor] : first);
};
// One page of `total` (pagination.total) rows in all; `next` present means more pages follow.
const page = (n, total, rows, next) => response({ pagination: { unit: "items", offset: 0, length: rows.length, total }, rows, ...(next ? { next } : {}) });

test('graph pages retain Unicode, long values, nested lists and cycle members exactly once', async () => {
  const long = 'שלום🙂'.repeat(1000);
  const first = response({ pagination: { unit: "items", offset: 0, length: 1, total: 2 }, rows: [{ title: long, nodes: ['a'], nodesTruncated: true }], summary: { witnesses: ['w1'] }, next: { nextPage: more('p2'), cycle0: more('c1'), 'summary.witnesses': more('w1') } });
  const pages = {
    c1: response({ pagination: { unit: "items", offset: 0, length: 1, total: 3 }, rows: ['b'], next: { nextPage: more('c2') } }),
    c2: response({ pagination: { unit: "items", offset: 0, length: 1, total: 3 }, rows: ['c'] }),
    w1: response({ pagination: { unit: "items", offset: 0, length: 1, total: 2 }, rows: ['w2'] }),
    p2: response({ pagination: { unit: "items", offset: 0, length: 1, total: 2 }, rows: [{ title: 'second', nodes: ['d'] }] }),
  };
  const saved = [];
  const received = [];
  const result = await readGraph({ operation: 'cycles', path: 'src' }, { run: fake(first, pages, received), save: (input, raw) => saved.push(structuredClone({ input, page: raw })) });
  assert.equal(result.rows[0].title, long);
  assert.deepEqual(result.rows.map((r) => r.nodes), [['a', 'b', 'c'], ['d']]);
  assert.deepEqual(result.summary.witnesses, ['w1', 'w2']);
  assert.equal(result.next, undefined);
  assert.equal(result.pagination, undefined);
  assert.equal(saved.length, 5);
  assert.equal(saved[0].page.results[0].data.rows[0].nodes.length, 1, 'raw pages are saved before joining');
  assert.ok(received.every((r) => r.tool === 'graphQuery'));
});

test('row paths from the workspace root come back as snapshot keys; the raw page is saved as served', async () => {
  const first = { results: [{ index: 0, data: { graph: { id: 'snapshot', root: 'packages/cli' }, pagination: { unit: 'items', offset: 0, length: 2, total: 3 }, rows: [{ id: 'src/a.ts#f', path: 'packages/cli/src/a.ts', line: 3 }, { path: 'packages/package.json', status: 'changed' }], next: { nextPage: more('p2') } } }] };
  const pages = { p2: { results: [{ index: 0, data: { graph: { id: 'snapshot', root: 'packages/cli' }, pagination: { unit: 'items', offset: 0, length: 1, total: 3 }, rows: [{ from: 'src/b.ts', path: 'packages/cli/src/b.ts', sites: [{ path: 'packages/cli/src/c.ts', line: 1 }] }], related: [{ kind: 'related', tool: 'lspSearch', input: { queries: [{ path: 'packages/cli/src/b.ts' }] } }] } }] } };
  const saved = [];
  const result = await readGraph({ operation: 'symbols', path: 'packages/cli' }, { run: fake(first, pages), save: (input, raw, data) => saved.push({ raw: structuredClone(raw), data }) });
  assert.deepEqual(result.rows.map((r) => r.path), ['src/a.ts', '../package.json', 'src/b.ts']);
  assert.equal(result.rows[2].sites[0].path, 'src/c.ts');
  assert.equal(saved[1].data.related[0].input.queries[0].path, 'packages/cli/src/b.ts', 'calls keep their paths');
  assert.equal(saved[0].raw.results[0].data.rows[0].path, 'packages/cli/src/a.ts', 'evidence is saved as served');
  assert.equal(saved[0].data.rows[0].path, 'src/a.ts');
});

test('a fresh query carries the response budget; continuations go back unchanged', async () => {
  const received = [];
  const first = response({ pagination: { unit: "items", offset: 0, length: 1, total: 2 }, rows: [1], next: { nextPage: more('c') } });
  const result = await readGraph({ operation: 'unresolved', target: ['a.rs', 'b.rs'], reasons: ['not-declared-in-repo'] }, { run: fake(first, { c: response({ pagination: { unit: "items", offset: 0, length: 1, total: 2 }, rows: [2] }) }, received) });
  assert.deepEqual(result.rows, [1, 2]);
  assert.deepEqual(received.map((r) => r.input), [{ queries: [{ operation: 'unresolved', target: ['a.rs', 'b.rs'], reasons: ['not-declared-in-repo'] }], responseChars: RESPONSE_CHARS }, { cursor: 'c' }]);
});

test('a scoped query with only a snapshot id rebases every page, including shared witness sources', async () => {
  const path = 'packages/example';
  const from = `${path}/a.ts#run`;
  const to = `${path}/b.ts#work`;
  const first = response({ from, rows: [{ to }], next: { nextPage: more('tail') } });
  const tail = response({ rows: [{ from, to }] });
  const data = await readGraph({ operation: 'witnesses', path }, { run: fake(first, { tail }) });
  assert.deepEqual(data.rows, [{ from: 'a.ts#run', to: 'b.ts#work' }, { from: 'a.ts#run', to: 'b.ts#work' }]);
});

test('a batched graph walk preserves the row index through cursors and nested evidence', async () => {
  const { readGraphs } = await import('../src/runtime/graph-pages.ts');
  const queries = [{ operation: 'symbols' }, { operation: 'cycles' }];
  const first = { shared: { data: { graph: { isPartial: true, partialReasons: ['filesSkipped'] } } }, results: [
    { index: 0, data: { rows: ['symbol'] } },
    { index: 1, data: { rows: [{ nodes: ['a'], nodesTruncated: true }], next: { cycle0: more('members') } } },
  ], next: more('second') };
  const second = { results: [{ index: 1, data: { rows: [{ nodes: ['c'] }] } }] };
  const calls = [];
  const answers = await readGraphs(queries, { run: fake(first, { second, members: response({ rows: ['b'] }) }, calls) });
  assert.deepEqual(answers.map((a) => a.rows), [['symbol'], [{ nodes: ['a', 'b'] }, { nodes: ['c'] }]]);
  assert.ok(answers.every((a) => a.graph?.isPartial && a.graph.partialReasons.includes('filesSkipped')));
  assert.deepEqual(calls.map((c) => c.input), [{ queries, responseChars: RESPONSE_CHARS }, { cursor: 'second' }, { cursor: 'members' }]);
  await assert.rejects(readGraphs(queries, { run: fake(response({ rows: [] }), {}) }), /missing.*1/i);
});

test('a split row and its later page are read through the reply\'s one next', async () => {
  // The first reply splits its row in two parts; the second part's reply carries the call for the row's next page.
  const first = { ...response({ pagination: { unit: "items", offset: 0, length: 1, total: 3 }, rows: [1] }), next: { tool: 'graphQuery', input: { cursor: 'rp' } } };
  const pages = { rp: { ...response({ pagination: { unit: "items", offset: 0, length: 1, total: 3 }, rows: [2] }), next: more('row') }, row: response({ pagination: { unit: "items", offset: 0, length: 1, total: 3 }, rows: [3] }) };
  const received = [];
  first.results[0].rowPart = { part: 1, of: 2 };
  pages.rp.results[0].rowPart = { part: 2, of: 2 };
  assert.deepEqual((await readGraph({ operation: 'hubs' }, { run: fake(first, pages, received), collectionPaths: ['/data/rows'] })).rows, [1, 2, 3]);
  assert.deepEqual(received.slice(1).map((r) => r.input.cursor), ['rp', 'row']);
});

test('missing, repeated, overlapping and failed pages cannot claim completion', async () => {
  await assert.rejects(readGraph({}, { run: async () => page(1, 2, [1]) }), /required continuation/);
  await assert.rejects(readGraph({}, { run: fake(page(1, 3, [1], { nextPage: more('same') }), { same: page(2, 3, [2], { nextPage: more('same') }) }) }), /Repeated/);
  await assert.rejects(readGraph({}, { run: fake(page(1, 2, [1], { nextPage: more('over') }), { over: page(2, 2, [2, 3]) }) }), /repeat rows/);
  await assert.rejects(readGraph({}, { run: async () => ({ results: [{ data: { errorCode: 'notFound', error: 'no snapshot for this exact path' } }] }) }), /notFound/);
  await assert.rejects(readGraph({}, { run: fake(page(1, 1, [{ nodes: ['a'] }], { 'other.list': more('x') }), {}) }), /Unknown graph evidence list/);
});

test('a page in the retired shape (results, total, offset) fails instead of reading as empty', async () => {
  await assert.rejects(readGraph({}, { run: async () => response({ total: 1, offset: 0, results: [1] }) }), /no rows array/);
});

test('partial tool evidence is rejected while optional leads stay optional', () => {
  assert.throws(() => requireCompleteToolResponse({ results: [{ data: { next: { nextPage: { kind: 'continue' } } } }] }), /Incomplete/);
  assert.throws(() => requireCompleteToolResponse({ results: [{ data: { isPartial: true } }] }), /Incomplete/);
  assert.doesNotThrow(() => requireCompleteToolResponse({ related: [{ kind: 'related' }], results: [{ data: { pagination: { hasMore: false } } }] }));
});

test('brief-only rendering retains long evidence and does not write HTML or alter source data', () => {
  const folder = tempDir('graph-brief-');
  const long = `${'🙂'.repeat(2000)}.ts`;
  const source = JSON.stringify({ section: '/repo', coverage: { files: 2, imports: 1, calls: 0 }, files: [{ id: long }, { id: 'b.ts' }], imports: [{ source: 'b.ts', target: long }], symbols: [], calls: [] });
  const data = join(folder, 'data.json');
  writeFileSync(data, source);
  const script = fileURLToPath(new URL('../src/runtime/commands/render.ts', import.meta.url));
  const result = spawnSync(process.execPath, [script, '--data', data], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(existsSync(join(folder, 'report.html')), false);
  assert.ok(readFileSync(join(folder, 'brief.txt'), 'utf8').includes(`PAGERANK (weighted, importance flows to dependencies): ${long}`));
  assert.equal(readFileSync(data, 'utf8'), source);
});

const edge = (source, target) => ({ source, target });

test('the brief leads with communities ranked by summed PageRank, before any file ranking', () => {
  const folder = tempDir('graph-brief-communities-');
  // Two triangles joined by one edge: two communities; the one the other depends on holds more PageRank.
  const files = ['a/x.ts', 'a/y.ts', 'a/z.ts', 'b/p.ts', 'b/q.ts', 'b/r.ts'].map((id) => ({ id }));
  const imports = [edge('a/x.ts', 'a/y.ts'), edge('a/y.ts', 'a/z.ts'), edge('a/z.ts', 'a/x.ts'), edge('b/p.ts', 'b/q.ts'), edge('b/q.ts', 'b/r.ts'), edge('b/r.ts', 'b/p.ts'), edge('a/x.ts', 'b/p.ts')];
  const data = join(folder, 'data.json');
  writeFileSync(data, JSON.stringify({ section: '/repo', coverage: { files: 6, imports: imports.length, calls: 0 }, files, imports, symbols: [], calls: [] }));
  const result = spawnSync(process.execPath, [fileURLToPath(new URL('../src/runtime/commands/render.ts', import.meta.url)), '--data', data], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
  const lines = readFileSync(join(folder, 'brief.txt'), 'utf8').split('\n');
  const at = lines.findIndex((l) => l.startsWith('COMMUNITIES by summed PageRank: '));
  assert.ok(at > 0 && at < lines.findIndex((l) => l.startsWith('PAGERANK')), lines.join('\n'));
  const ranks = [...lines[at].matchAll(/PageRank ([\d.e-]+)/g)].map((m) => Number(m[1]));
  assert.equal(ranks.length, 2, lines[at]);
  assert.ok(ranks[0] >= ranks[1], lines[at]);
  assert.match(lines[at], /^COMMUNITIES by summed PageRank: b\b.*top b\//);
});

test('a frozen snapshot retains large source files inside the result workspace', () => {
  const folder = tempDir('graph-frozen-');
  const source = '🙂'.repeat(300_000);
  writeFileSync(join(folder, 'large.ts'), source);
  const fakeCli = join(folder, 'cli.mjs');
  writeFileSync(fakeCli, `#!/usr/bin/env node
${fakeCatalog}
const [,,tool,,json] = process.argv;
const out = (data) => console.log(JSON.stringify({results:[{index:0,data}]}));
const row = tool === 'schema' ? {} : JSON.parse(json ?? '{}').queries?.[0] ?? {};
if(tool==='schema') console.log(JSON.stringify({querySchema:{properties:{target:{anyOf:[{type:'string'},{type:'array',maxItems:100}]}}}}));
else if(tool==='graphBuild') {
  if(row.path === ${JSON.stringify(folder)}) { out({errorCode:'executionFailed',error:'the tree changed during graph analysis'}); process.exit(5); }
  out({graph:'frozen',root:row.path,counts:{nodes:0,edges:0,nodesByKind:{file:1}}});
} else if(tool==='structureSearch') out({files:[{dir:${JSON.stringify(folder)},files:['large.ts']}]});
else out({graph:{id:'frozen'},rows:[],summary:{health:{},byDetector:{}}});`, { mode: 0o755 });
  const out = join(folder, '.octocode', 'result');
  const script = fileURLToPath(new URL('../src/runtime/commands/build.ts', import.meta.url));
  const result = spawnSync(process.execPath, [script, folder, '--out', out, '--lsp', 'off'], { encoding: 'utf8', env: { ...process.env, OCTOCODE_HOME: HOME, OCTOCODE_CLI: `${process.execPath} ${fakeCli}` } });
  assert.equal(result.status, 0, result.stderr);
  const data = JSON.parse(gunzipSync(readFileSync(join(out, 'chunks', 'root', 'data.json.gz'))).toString('utf8'));
  assert.equal(data.frozen, true);
  assert.ok(data.snapshot.root.startsWith(join(out, 'chunks', 'root', 'tmp', 'frozen-')));
  assert.equal(readFileSync(join(data.snapshot.root, 'large.ts'), 'utf8'), source);
});

test('graph answers restate workspace-relative file references as snapshot keys, ids that are not paths stay', () => {
  const data = {
    graph: { id: 'snapshot', root: 'app' },
    rows: [
      { id: 'app/src/spec.ts', kind: 'file', path: 'app/src/spec.ts' },
      { id: 'src/spec.ts#parse', kind: 'function', path: 'app/src/spec.ts' },
      { id: 'pkg:zod', kind: 'package' },
      { id: '6d872d9fa444', subject: 'app/src/a.ts', evidence: { members: ['app/src/a.ts', 'app/src/b.ts'], witness: [{ from: 'app/src/a.ts', to: 'app/src/b.ts' }], dirs: ['app'], mentionedIn: { a: ['app/docs/README.md:3'] } } },
      { path: 'package.json' },
    ],
    related: [{ input: { target: 'app/src/spec.ts' } }],
  };
  const scoped = scopePaths(structuredClone(data));
  assert.deepEqual(scoped.rows.map((row) => row.id), ['src/spec.ts', 'src/spec.ts#parse', 'pkg:zod', '6d872d9fa444', undefined]);
  assert.equal(scoped.rows[0].path, 'src/spec.ts');
  assert.equal(scoped.rows[3].subject, 'src/a.ts');
  assert.deepEqual(scoped.rows[3].evidence, { members: ['src/a.ts', 'src/b.ts'], witness: [{ from: 'src/a.ts', to: 'src/b.ts' }], dirs: ['.'], mentionedIn: { a: ['docs/README.md:3'] } });
  assert.equal(scoped.rows[4].path, '../package.json');
  assert.deepEqual(scoped.related, data.related);
});

test('large sections page disjoint file groups concurrently and keep every occurrence', async () => {
  const { readSectionRows } = await import('../src/runtime/section.ts');
  const files = ['a.ts', 'b.ts', 'c.ts'];
  let active = 0, peak = 0;
  const targets = [];
  const walk = async (fields) => {
    active++;
    peak = Math.max(peak, active);
    await new Promise(resolve => setImmediate(resolve));
    active--;
    return fields.map(row => {
      if (row.operation === 'find') return {rows: files.map(id => ({id}))};
      if (!row.target) return {rows: []};
      targets.push([row.operation, row.target]);
      return {rows: row.target.flatMap(id => [id, id])};
    });
  };
  const { pages, groups } = await readSectionRows({counts:{nodes:9,edges:6,nodesByKind:{file:3}}, jobs:2, graphBatch:5, fileGroup:2, walk});
  assert.equal(groups, 2);
  assert.equal(peak, 2);
  assert.deepEqual(pages[4].rows, files.flatMap(id => [id, id]));
  assert.deepEqual(pages[5].rows, pages[4].rows);
  assert.deepEqual(targets.filter(([op]) => op === 'witnesses').map(([,f]) => f).flat(), files);
});

test('a partial file inventory uses complete untargeted symbol and witness walks', async () => {
  const { readSectionRows } = await import('../src/runtime/section.ts');
  const calls = [];
  const walk = async fields => fields.map(row => {
    calls.push(row);
    return {rows: row.operation === 'find' ? [{id:'a.ts'}] : []};
  });
  const result = await readSectionRows({counts:{nodes:5,edges:3,nodesByKind:{file:3}}, jobs:2, graphBatch:2, fileGroup:1, walk});
  assert.equal(result.groups, 1);
  assert.equal(calls.length, 6);
  assert.ok(calls.every(row => !row.target));
});

test('absolute query roots and relative graph roots use the effective native workspace, including from another cwd', () => {
  const base='/workspace', path=join(base,'projects','pkg');
  for (const graph of [{id:'id'}, {id:'id',root:'projects/pkg'}, {id:'id',root:path}]) {
    const answer = scopePaths({graph,rows:[{id:'projects/pkg/main.ts',path:'projects/pkg/main.ts'}]},path,base);
    assert.equal(answer.rows[0].id,'main.ts');
    assert.equal(answer.rows[0].path,'main.ts');
  }
});

test('a mention keeps any characters in its path, a line break included', () => {
  const data = { graph: { root: 'app' }, rows: [{ evidence: { mentionedIn: { a: ['app/docs/odd\nname.md:7', 'app/x.md'] } } }] };
  const scoped = scopePaths(data, 'app', '/ws');
  assert.deepEqual(scoped.rows[0].evidence.mentionedIn.a, ['docs/odd\nname.md:7', 'x.md']);
});

test('a graph outside the workspace keeps its answer paths: the engine already answers relative to the graph root', async () => {
  const inside = scopePaths({ graph: { root: '/ws/pkg' }, rows: [{ id: 'src/a.ts#f', path: 'pkg/src/a.ts' }] }, undefined, '/ws');
  assert.equal(inside.rows[0].path, 'src/a.ts', 'inside the workspace, workspace-relative paths are re-rooted');
  const outside = scopePaths({ graph: { root: '/tmp/clone' }, rows: [{ id: 'src/a.ts#f', path: 'src/a.ts' }] }, undefined, '/ws');
  assert.equal(outside.rows[0].path, 'src/a.ts');
});

test('the frozen copy skips the directories a build never reads and copies the rest, symlinks and a single file included', async () => {
  const { freeze } = await import(new URL('../src/runtime/section.ts', import.meta.url).href);
  const { SKIPPED_DIRS } = await import(new URL('../src/runtime/lib.ts', import.meta.url).href);
  const folder = tempDir('graph-freeze-');
  const src = join(folder, 'build');
  mkdirSync(join(src, 'pkg', 'nested'), { recursive: true });
  writeFileSync(join(src, 'a.ts'), 'a');
  writeFileSync(join(src, 'pkg', 'nested', 'b.ts'), 'b');
  for (const d of SKIPPED_DIRS) {
    mkdirSync(join(src, d), { recursive: true });
    writeFileSync(join(src, d, 'x.ts'), 'x');
    mkdirSync(join(src, 'pkg', d), { recursive: true });
    writeFileSync(join(src, 'pkg', d, 'x.ts'), 'x');
  }
  symlinkSync('a.ts', join(src, 'link.ts'));
  const out = join(folder, 'out');
  const copy = freeze(src, out);
  assert.ok(copy.startsWith(join(out, 'tmp', 'frozen-')));
  assert.deepEqual(readdirSync(copy).sort(), ['a.ts', 'link.ts', 'pkg']);
  assert.deepEqual(readdirSync(join(copy, 'pkg')).sort(), ['nested']);
  assert.equal(readFileSync(join(copy, 'pkg', 'nested', 'b.ts'), 'utf8'), 'b');
  assert.equal(readlinkSync(join(copy, 'link.ts')), 'a.ts');
  const file = freeze(join(src, 'a.ts'), out);
  assert.equal(readFileSync(file, 'utf8'), 'a');
});
