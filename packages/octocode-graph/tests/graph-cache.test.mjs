// V15 and V16: the shared graph cache. A second build of an unchanged tree into a new directory pages no chunk and
// probes no declaration; changing one file, the engine, one option or a config outside the chunks misses exactly the
// keys that hold it, and each miss names the key part that changed. `cache prune` keeps the cache under its bound.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { gunzipSync, gzipSync } from 'node:zlib';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { tempDir, fakeCatalog } from './test-tmp.mjs';

const here = fileURLToPath(new URL('../src/runtime/', import.meta.url));

// A fake engine whose graph follows the files on disk (one declaration per file, `a.ts` calling `b.ts`), with an
// LSP route and a callees answer per declaration. Every paging query and every callees probe appends to the log.
const FAKE = String.raw`#!/usr/bin/env node
${fakeCatalog}
const { createHash } = require('node:crypto');
const { appendFileSync, existsSync, readFileSync, readdirSync, writeFileSync } = require('node:fs');
const { join, relative, basename } = require('node:path');
const [root, log] = [process.env.FAKE_ROOT, process.env.FAKE_LOG];
const a = process.argv.slice(2), print = (v) => console.log(JSON.stringify(v));
const out = (data) => print({ results: [{ index: 0, data }] });
const input = JSON.parse(a.find((x) => x.startsWith('{')) ?? '{}'), row = input.queries?.[0] ?? {};
const list = (dir) => readdirSync(dir, { recursive: true, withFileTypes: true }).filter((d) => d.isFile()).map((d) => relative(dir, join(d.parentPath, d.name))).filter((p) => !p.startsWith('.octocode'));
const code = (dir) => list(dir).filter((p) => p.endsWith('.ts')).toSorted();
function graph(dir) {
  const files = code(dir), W = [], S = [];
  // Two declarations per file: lookups of one file's declarations run concurrently.
  for (const f of files) S.push({ id: f + '#' + basename(f)[0], path: f, symbolName: basename(f)[0], kind: 'function', line: 1, endLine: 1, exported: true }, { id: f + '#' + basename(f)[0] + '2', path: f, symbolName: basename(f)[0] + '2', kind: 'function', line: 2, endLine: 2, exported: true });
  if (files.includes('pkg/a/a.ts') && files.includes('pkg/a/b.ts')) W.push({ edge: 'imports', from: 'pkg/a/a.ts', to: 'pkg/a/b.ts', path: 'pkg/a/a.ts', line: 1, confidence: 'high' }, { edge: 'calls', from: 'pkg/a/a.ts#a', to: 'pkg/a/b.ts#b', path: 'pkg/a/a.ts', line: 1, confidence: 'high' });
  return { files, W, S };
}
const page = (rows) => out({ graph: { id: row.graph }, rows });
if (a[0] === 'schema') print({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } });
else if (a[0] === 'lsp-server') print({ routes: [{ extension: '.ts', available: true, server: { command: process.execPath, args: ['--stdio'], source: 'bundled', languageId: 'typescript' } }] });
else if (a[0] === 'structureSearch') { const files = list(row.path); appendFileSync(log, 'listing ' + relative(root, row.path) + '\n'); out({ files: [{ [row.path + '/']: files }], summary: { files: files.length } }); }
else if (a[0] === 'lspSearch') {
  if (row.operation === 'documentSymbols') print({ results: [] });
  else {
    appendFileSync(log, input.queries.map((q) => 'callees ' + relative(root, q.path) + '#' + q.symbolName + '\n').join(''));
    // a's callee is b in the sibling b.ts, at its declaration line.
    print({ results: input.queries.map((q, index) => ({ index, data: { files: q.symbolName === 'a' ? [{ path: relative(root, q.path), matches: ['1-1:function b (path ' + relative(root, join(q.path, '..', 'b.ts')) + ', at 1:1)'] }] : [] } })) });
  }
}
else if (a[0] === 'graphBuild') {
  const files = Object.fromEntries(list(row.path).map((p) => [p, readFileSync(join(row.path, p), 'utf8')]));
  const revision = existsSync(log + '.revision') ? readFileSync(log + '.revision', 'utf8') : '';
  const id = revision + 'snap-' + createHash('sha1').update(row.path + JSON.stringify(files) + JSON.stringify(row.exclude ?? [])).digest('hex').slice(0, 12);
  appendFileSync(log, 'graphBuild ' + relative(root, row.path) + '\n');
  writeFileSync(log + '.' + id + '.json', JSON.stringify(files));
  out({ graph: id, root: row.path, counts: { nodes: code(row.path).length, edges: revision === 'more' ? 2 : 1 } });
} else {
  if (row.operation !== 'stale') appendFileSync(log, 'page ' + row.operation + '\n');
  const g = graph(row.path);
  if (row.operation === 'stale') {
    // The files that differ from the snapshot's, as the engine's stale check reports them.
    const before = existsSync(log + '.' + row.graph + '.json') ? JSON.parse(readFileSync(log + '.' + row.graph + '.json', 'utf8')) : {};
    const rows = list(row.path).filter((p) => before[p] !== readFileSync(join(row.path, p), 'utf8')).map((p) => ({ path: relative(root, join(row.path, p)), status: 'changed' }));
    out({ graph: { id: row.graph }, rows, fresh: rows.length === 0, analysisCurrent: true });
  }
  else if (row.operation === 'find') page(g.files.map((id) => ({ id: relative(root, join(row.path, id)), kind: 'file', language: 'typescript' })));
  else if (row.operation === 'witnesses') page(g.W);
  else if (row.operation === 'symbols') page(g.S.map((s) => ({ ...s, path: relative(root, join(row.path, s.path)) })));
  else out({ graph: { id: row.graph }, rows: [], summary: { health: {}, byDetector: {} } });
}`;

const REPO = {
  'package.json': '{"name":"root","private":true}\n',
  'pkg/a/package.json': '{"name":"a"}\n',
  'pkg/a/a.ts': "import { b } from './b';\nexport function a() { b(); }\n",
  'pkg/a/b.ts': 'export function b() {}\n',
  'pkg/c/package.json': '{"name":"c"}\n',
  'pkg/c/c.ts': 'export function c() {}\n',
};

function setup() {
  const base = tempDir('graph-cache-');
  const root = join(base, 'repo');
  for (const [name, text] of Object.entries(REPO)) {
    mkdirSync(dirname(join(root, name)), { recursive: true });
    writeFileSync(join(root, name), text);
  }
  const cli = join(base, 'cli.cjs');
  writeFileSync(cli, FAKE, { mode: 0o755 });
  const log = join(base, 'calls.log');
  writeFileSync(log, '');
  const home = join(base, 'home');
  const env = {
    ...process.env,
    OCTOCODE_CLI: `${process.execPath} ${cli}`,
    FAKE_ROOT: root,
    FAKE_LOG: log,
    WORKSPACE_ROOT: root,
    OCTOCODE_HOME: home,
  };
  delete env.OCTOCODE_GRAPH_HOME;
  let n = 0;
  // One build into a new directory; its calls (paging queries, callees probes) and its `cache` events.
  const build = (...flags) => {
    const before = readFileSync(log, 'utf8').split('\n').filter(Boolean).length;
    const out = join(base, `out-${++n}`);
    const r = spawnSync(
      process.execPath,
      [
        join(here, 'commands', 'build.ts'),
        root,
        '--out',
        out,
        '--lsp',
        'all',
        '--explain-cache',
        ...flags,
      ],
      { encoding: 'utf8', cwd: root, env }
    );
    assert.equal(r.status, 0, r.stderr);
    const calls = readFileSync(log, 'utf8')
      .split('\n')
      .filter(Boolean)
      .slice(before);
    const events = readFileSync(join(out, 'events.jsonl'), 'utf8')
      .split('\n')
      .filter(Boolean)
      .map(l => JSON.parse(l));
    const cache = events.filter(e => e.type === 'cache');
    return {
      out,
      stderr: r.stderr,
      summary: JSON.parse(r.stdout),
      data: JSON.parse(readFileSync(join(out, 'data.json'), 'utf8')),
      listings: calls.filter(c => c.startsWith('listing ')),
      builds: calls.filter(c => c.startsWith('graphBuild ')).length,
      pages: calls.filter(c => c.startsWith('page ')).length,
      probes: calls
        .filter(c => c.startsWith('callees '))
        .map(c => c.slice(8))
        .toSorted(),
      chunk: id => cache.filter(e => e.scope === 'chunk' && e.id === id).at(-1),
      lsp: file => cache.filter(e => e.scope === 'lsp' && e.id === file).at(-1),
    };
  };
  return { base, root, cli, home, env, build };
}

// What two builds of the same content must agree on (paths and times aside). The LSP pass appends the symbols and
// calls it learns in the order batches finish, so those compare as sets.
const byKey = (rows, key) =>
  rows.toSorted((x, y) => (key(x) < key(y) ? -1 : key(x) > key(y) ? 1 : 0));
const graphOf = d => ({
  files: d.files.map(({ id, kind, language, chunk, roles }) => ({
    id,
    kind,
    language,
    chunk,
    roles,
  })),
  imports: d.imports,
  calls: byKey(d.calls, c => `${c.source}>${c.target}`),
  symbols: byKey(d.symbols, x => x.id),
  externals: d.externals,
  chunks: d.chunks,
});

test('V15: a second build of an unchanged tree pages no chunk and probes no declaration', () => {
  const { build } = setup();
  const first = build();
  assert.ok(first.pages > 0, 'the first build pages its chunks');
  assert.deepEqual(first.probes, [
    'pkg/a/a.ts#a',
    'pkg/a/a.ts#a2',
    'pkg/a/b.ts#b',
    'pkg/a/b.ts#b2',
    'pkg/c/c.ts#c',
    'pkg/c/c.ts#c2',
  ]);
  assert.deepEqual(first.summary.cache.lsp, { hit: 0, miss: 6 });
  assert.deepEqual(first.summary.cache.chunks, { hit: 0, miss: 1 });
  assert.equal(first.chunk('root').reason.part, 'none');

  const second = build();
  assert.equal(second.pages, 0, 'no chunk is paged again');
  assert.deepEqual(second.probes, [], 'no LSP probe runs');
  assert.deepEqual(second.summary.cache, {
    enabled: true,
    chunks: { hit: 1, miss: 0 },
    lsp: { hit: 6, miss: 0 },
  });
  assert.deepEqual(
    graphOf(second.data),
    graphOf(first.data),
    'data.json equals the first build apart from paths and times'
  );
  assert.equal(second.data.callStats.cached, 6);
  assert.equal(second.data.callStats.probed, 0);
  assert.ok(
    second.data.calls.some(
      c =>
        c.source === 'pkg/a/a.ts#a' &&
        c.target === 'pkg/a/b.ts#b' &&
        c.via === 'both'
    ),
    'the cached answer confirms the call'
  );
  // The restored chunk has its result and evidence in the new directory.
  for (const id of ['root']) {
    assert.ok(existsSync(join(second.out, 'chunks', id, 'data.json.gz')));
    assert.ok(
      existsSync(join(second.out, 'chunks', id, 'evidence', 'ingest.json.gz'))
    );
  }
  assert.match(second.stderr, /cache chunk root hit/);
});

test('V15: one file, the engine, one option and an outside config each miss exactly the keys that hold them', () => {
  const { root, cli, build } = setup();
  build();
  // One file: its chunk misses and names it; its declaration's probe group and the caller whose answer points into
  // it miss; the other chunk and its declarations hit.
  writeFileSync(
    join(root, 'pkg/a/b.ts'),
    'export function b() { return 1; }\n'
  );
  const file = build();
  assert.equal(file.chunk('root').state, 'miss');
  assert.deepEqual(file.chunk('root').reason.part, 'file');
  assert.match(
    file.chunk('root').reason.detail,
    /^pkg\/a\/b\.ts [0-9a-f]{12} → [0-9a-f]{12}$/
  );
  assert.equal(
    file.probes.length,
    4,
    'a 1-line body edit invalidates the edited file and its caller/importer, preserving unrelated files in graph-cache/lsp/'
  );
  assert.deepEqual(file.summary.cache.lsp, { hit: 2, miss: 4 });
  assert.equal(file.lsp('pkg/a/b.ts').reason.part, 'file');
  assert.equal(file.lsp('pkg/a/a.ts').reason.part, 'callee');
  assert.equal(file.lsp('pkg/c/c.ts').state, 'hit');
  assert.equal(file.lsp('pkg/c/c.ts').hits, 2);

  // The engine: a new executable misses every chunk and every answer.
  writeFileSync(cli, `${readFileSync(cli, 'utf8')}\n// engine v2\n`, {
    mode: 0o755,
  });
  const engine = build();
  for (const id of ['root'])
    assert.equal(engine.chunk(id).reason.part, 'engine');
  assert.equal(engine.probes.length, 6);
  assert.equal(engine.lsp('pkg/c/c.ts').reason.part, 'engine');

  // One option that changes output: every chunk's exclude list.
  const option = build('--exclude', 'generated');
  for (const id of ['root'])
    assert.equal(option.chunk(id).reason.part, 'option exclude');
  assert.equal(
    option.probes.length,
    6,
    'a different snapshot scope invalidates all binding answers'
  );
  // Back to the default options: both entries are still there.
  assert.deepEqual(build().summary.cache.chunks, { hit: 1, miss: 0 });

  // A config the engine reads outside every chunk (the root manifest) misses through the entries' inputs.
  writeFileSync(
    join(root, 'package.json'),
    '{"name":"root","private":true,"workspaces":["pkg/*"]}\n'
  );
  const config = build();
  for (const id of ['root']) {
    assert.equal(config.chunk(id).reason.part, 'file');
    assert.match(config.chunk(id).reason.detail, /package\.json/);
  }
  assert.equal(config.lsp('pkg/c/c.ts').reason.part, 'configs');
});

test('V15: --no-cache neither reads nor writes; a corrupt entry is a logged miss that is rewritten', () => {
  const { home, build } = setup();
  const off = build('--no-cache');
  assert.equal(off.summary.cache.enabled, false);
  assert.equal(off.chunk('root').state, 'off');
  assert.ok(
    !existsSync(join(home, 'graph-cache', 'chunks')),
    'nothing is written'
  );
  build();
  // Corrupt every chunk entry's meta.json and one LSP answer.
  const chunks = join(home, 'graph-cache', 'chunks');
  for (const s of readdirSync(chunks).filter(d => d !== 'sections'))
    for (const k of readdirSync(join(chunks, s)))
      writeFileSync(join(chunks, s, k, 'meta.json'), '{not json');
  const again = build();
  assert.equal(again.chunk('root').state, 'miss');
  assert.ok(again.pages > 0);
  const notes = readFileSync(join(again.out, 'events.jsonl'), 'utf8')
    .split('\n')
    .filter(Boolean)
    .map(l => JSON.parse(l))
    .filter(e => e.type === 'note');
  assert.ok(
    notes.some(e => /graph cache: corrupt entry/.test(e.text)),
    'the corrupt entry is logged'
  );
  assert.deepEqual(
    build().summary.cache.chunks,
    { hit: 1, miss: 0 },
    'and rewritten'
  );
});

test('V16: cache stats counts entries; prune --max-bytes evicts the least recently used under the bound', () => {
  const { root, env, build } = setup();
  build();
  writeFileSync(
    join(root, 'pkg/c/c.ts'),
    'export function c() { return 2; }\n'
  );
  build();
  const run = (...args) => {
    const r = spawnSync(
      process.execPath,
      [join(here, 'commands', 'cache.ts'), ...args],
      { encoding: 'utf8', env }
    );
    return {
      status: r.status,
      out: r.stdout ? JSON.parse(r.stdout) : null,
      stderr: r.stderr,
    };
  };
  const stats = run('stats').out;
  assert.equal(
    stats.byKind.chunk.entries,
    2,
    'one shared snapshot per source revision'
  );
  assert.ok(stats.byKind.lsp.entries >= 3);
  assert.equal(
    stats.entries,
    Object.values(stats.byKind).reduce((a, k) => a + k.entries, 0)
  );
  const bound = Math.floor(stats.bytes / 2);
  const pruned = run('prune', '--max-bytes', String(bound)).out;
  assert.ok(
    pruned.after.bytes <= bound,
    `pruned to ${pruned.after.bytes} <= ${bound}`
  );
  assert.equal(pruned.before.bytes - pruned.removed.bytes, pruned.after.bytes);
  assert.ok(pruned.removed.entries > 0);
  assert.equal(run('stats').out.bytes, pruned.after.bytes);
  assert.equal(run('prune').status, 2, 'prune needs a bound');
  assert.equal(run('prune', '--max-bytes', '0').out.after.entries, 0);
});

test('derived entries round-trip by namespace and parts; a corrupt one is a logged miss', async () => {
  const { getDerived, putDerived } =
    await import('../src/runtime/graph-cache.ts');
  const home = tempDir('graph-cache-derived-');
  const logs = [];
  const opts = { home, log: t => logs.push(t) };
  assert.equal(
    getDerived('package-closure', { name: 'x', version: '1.0.0' }, opts),
    null
  );
  putDerived(
    'package-closure',
    { name: 'x', version: '1.0.0' },
    { bytes: 10 },
    opts
  );
  assert.deepEqual(
    getDerived('package-closure', { version: '1.0.0', name: 'x' }, opts),
    { bytes: 10 },
    'part order does not change the key'
  );
  assert.equal(
    getDerived('package-closure', { name: 'x', version: '1.0.1' }, opts),
    null
  );
  const dir = join(home, 'derived', 'package-closure');
  const [s] = readdirSync(dir);
  const [f] = readdirSync(join(dir, s));
  writeFileSync(join(dir, s, f), gzipSync('{"format":1'));
  assert.equal(
    getDerived('package-closure', { name: 'x', version: '1.0.0' }, opts),
    null
  );
  assert.match(logs[0], /corrupt entry/);
  assert.ok(
    !existsSync(join(dir, s, f)),
    'removed so the next write replaces it'
  );
  assert.ok(gunzipSync);
});

test('V15: a refresh fills the shared cache, so a build of the refreshed tree into a new directory reuses it', () => {
  const { root, env, build } = setup();
  const first = build();
  writeFileSync(
    join(root, 'pkg/c/c.ts'),
    'export function c() { return 3; }\n'
  );
  const r = spawnSync(
    process.execPath,
    [join(here, 'commands', 'refresh.ts'), first.out, '--lsp', 'all'],
    { encoding: 'utf8', cwd: root, env }
  );
  assert.equal(r.status, 0, r.stderr);
  assert.deepEqual(JSON.parse(r.stdout).chunks, ['root']);
  const after = build();
  assert.equal(after.pages, 0, 'the chunk the refresh rebuilt is reused');
  assert.deepEqual(after.probes, []);
  assert.deepEqual(after.summary.cache.chunks, { hit: 1, miss: 0 });
});

// The package ships without the config contract, so it spells the setting variables itself; a variable the
// contract adds or renames must reach the settings digest, or a snapshot built under other settings is reused.
test('the settings digest covers every variable the config contract binds to a setting', async () => {
  const { SETTING_ENV } = await import(
    new URL('../src/runtime/graph-cache.ts', import.meta.url).href
  );
  const { CONFIG_FIELDS } = await import('@octocodeai/config');
  const bound = CONFIG_FIELDS.flatMap(field =>
    field.env ? [field.env.name] : []
  );
  assert.ok(bound.length > 0);
  assert.deepEqual([...SETTING_ENV].toSorted(), bound.toSorted());
});

// registry.ts spells the home resolution itself (the package ships without @octocodeai/config); it must agree.
test('the registry home resolves OCTOCODE_HOME as the config contract does', async () => {
  const { registryHome } = await import(
    new URL('../src/runtime/registry.ts', import.meta.url).href
  );
  const { getOctocodeHome } = await import('@octocodeai/config');
  const cases = [
    { OCTOCODE_HOME: '/tmp/oh' },
    { OCTOCODE_HOME: '  /tmp/oh  ' },
    { OCTOCODE_HOME: '' },
    { OCTOCODE_HOME: '   ' },
    {},
  ];
  for (const env of cases)
    assert.equal(
      registryHome(env),
      join(getOctocodeHome(env), 'graph-registry'),
      JSON.stringify(env)
    );
});

test('uppercase source extensions and JVM/C++ build manifests hash content instead of listed-only', async () => {
  const { RunCache, packageIdentity } = await import(
    new URL('../src/runtime/graph-cache.ts', import.meta.url).href
  );
  const dir = tempDir('graph-cache-case-');
  const home = join(dir, 'home');
  const repo = join(dir, 'repo');
  mkdirSync(repo, { recursive: true });
  writeFileSync(join(repo, 'UPPER.TS'), 'export const x = 1;\n');
  writeFileSync(join(repo, 'CMakeLists.txt'), 'project(demo)\n');
  const cli = join(dir, 'cli.cjs');
  writeFileSync(cli, FAKE, { mode: 0o755 });
  const prev = process.env.OCTOCODE_CLI;
  const prevWs = process.env.WORKSPACE_ROOT;
  process.env.OCTOCODE_CLI = `${process.execPath} ${cli}`;
  process.env.WORKSPACE_ROOT = repo;
  try {
    const cache = new RunCache({ enabled: true }, () => {}, home);
    const req = {
      id: 'root',
      section: repo,
      sectionDir: repo,
      files: ['UPPER.TS', 'CMakeLists.txt'],
      extensions: new Set(['ts']),
      exclude: [],
      file: null,
      cross: [],
    };
    const first = await cache.chunk(req);
    writeFileSync(join(repo, 'UPPER.TS'), 'export const x = 2;\n');
    const afterUpper = await cache.chunk(req);
    assert.notEqual(
      afterUpper.key,
      first.key,
      'uppercase .TS content edits must invalidate the chunk key'
    );
    writeFileSync(join(repo, 'CMakeLists.txt'), 'project(demo2)\n');
    const afterCmake = await cache.chunk(req);
    assert.notEqual(
      afterCmake.key,
      afterUpper.key,
      'CMakeLists.txt content edits must invalidate the chunk key'
    );
    assert.match(packageIdentity().code, /^[0-9a-f]{64}$/);
  } finally {
    if (prev === undefined) delete process.env.OCTOCODE_CLI;
    else process.env.OCTOCODE_CLI = prev;
    if (prevWs === undefined) delete process.env.WORKSPACE_ROOT;
    else process.env.WORKSPACE_ROOT = prevWs;
  }
});

for (const revision of ['more', 'same-counts']) {
  test(`a replaced native snapshot is exported once even when the cache key is unchanged: ${revision}`, () => {
    const { base, build } = setup();
    build();
    writeFileSync(join(base, 'calls.log.revision'), revision);
    const rebuilt = build();
    assert.equal(rebuilt.builds, 1);
    assert.equal(rebuilt.chunk('root').reason?.part, 'engine');
    assert.ok(rebuilt.pages > 0);
    assert.equal(build().pages, 0, 'the replacement is reusable');
  });
}

test('a damaged compressed chunk is rebuilt from the current snapshot and repaired', () => {
  const { home, build } = setup();
  const key = build().chunk('root').key;
  const dir = join(home, 'graph-cache', 'chunks', key.slice(0, 2), key);
  writeFileSync(join(dir, 'data.json.gz'), 'broken');
  const rebuilt = build();
  assert.equal(rebuilt.builds, 1);
  assert.ok(rebuilt.pages > 0);
  assert.equal(rebuilt.chunk('root').state, 'miss');
  assert.equal(build().pages, 0);
});

test('scoped builds only list named trees, can extend and refresh without scanning the repository', () => {
  const { build, root, base, env } = setup();
  const first = build('--scope', 'pkg/a', '--max-files', '2');
  assert.deepEqual(first.listings, ['listing pkg/a']);
  assert.equal(first.summary.files, 2);
  assert.deepEqual(first.data.coverage.scopes, ['pkg/a']);
  assert.ok(first.data.coverage.partialReasons.includes('selectedScopes'));
  const next = build('--extend', first.out, '--scope', 'pkg/c', '--max-files', '3');
  assert.deepEqual(next.listings, ['listing pkg/a', 'listing pkg/c']);
  assert.equal(next.summary.files, 3);
  assert.equal(next.summary.cache.chunks.hit, 1);
  assert.deepEqual(next.data.coverage.scopes, ['pkg/a', 'pkg/c']);
  const refresh = () => spawnSync(process.execPath, [join(here, 'commands', 'refresh.ts'), next.out], {encoding:'utf8', cwd:root, env});
  writeFileSync(join(root,'outside.ts'), 'export function outside() {}');
  const result = refresh();
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout).chunks, []);
  assert.deepEqual(JSON.parse(readFileSync(join(next.out,'listing.json'))).sort(), Object.keys(REPO).filter(f => f.startsWith('pkg/')).sort());
  writeFileSync(join(root,'pkg/c/c.ts'), 'export function c() { return 1; }');
  const edited = refresh();
  assert.equal(edited.status, 0, edited.stderr);
  assert.deepEqual(JSON.parse(edited.stdout).chunks, ['pkg-c']);
  const data = JSON.parse(readFileSync(join(next.out,'data.json')));
  assert.ok(data.snapshot.isPartial);
  assert.ok(data.chunks.every(c => c.native.graph && c.native.path === join(root, c.path)));
  assert.deepEqual(data.chunks.map(c => c.files), [2,1]);
  writeFileSync(join(root,'pkg/c/extra.ts'), 'export function extra() {}');
  const previous = readFileSync(join(next.out,'data.json'));
  const over = refresh();
  assert.notEqual(over.status, 0);
  assert.match(over.stderr, /max-files/);
  assert.deepEqual(readFileSync(join(next.out,'data.json')), previous);
  assert.doesNotMatch(readFileSync(join(base,'calls.log'),'utf8'), /^listing $/m);
});
