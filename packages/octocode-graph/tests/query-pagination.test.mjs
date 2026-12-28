import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { runQuery } from '../src/runtime/query.ts';
import { sha256 } from '../src/runtime/paging/hash.ts';
import { RERANK, withProvider } from '../src/runtime/search-provider.ts';
import { tempDir } from './test-tmp.mjs';

const commands = fileURLToPath(new URL('../src/runtime/commands/', import.meta.url));

// Distinct import occurrences, a test edge, a type-only edge and multibyte paths
// make loss, duplication and filter drift visible across a continuation walk.
function graph(size = 32) {
  const entry = 'src/entry space.ts';
  const ids = [entry, ...Array.from({ length: size }, (_, i) => `src/節点-${i}.ts`), 'test/entry.test.ts'];
  const D = {
    section: '/pagination-fixture',
    files: ids.map(id => ({ id, label: id.split('/').at(-1), language: 'typescript', chunk: 'root' })),
    symbols: ids.map((file, i) => ({ id: `${file}#f${i}`, file, name: `f${i}`, kind: 'function', line: 1, endLine: 2 })),
    calls: [],
    imports: ids.slice(1).map((target, i) => ({
      source: entry, target, line: i + 1, lines: [i + 1, i + size + 1],
      count: 2, confidence: 'high', test: target.startsWith('test/'),
      resolution: ['static-import'], kinds: ['static-import'], load: 'eager',
    })),
  };
  computeMetrics(D);
  return { D, entry };
}

const unlimited = (D, query) => runQuery(D, `${query} --tokens ${Number.MAX_SAFE_INTEGER}`);
const arrays = value => Object.fromEntries(Object.entries(value).filter(([, data]) => Array.isArray(data)));

function walk(D, query, budget, expected) {
  const pages = [];
  const seen = new Set();
  let next = `${query} --tokens ${budget}`;
  const evidenceCount = Object.values(arrays(expected)).reduce((sum, rows) => sum + rows.length, 0);
  // Each page must advance through at least one complete value. Scalar evidence
  // can occupy its own oversized page, hence the finite allowance per field.
  const possiblePages = evidenceCount + Object.keys(expected).length + 1;
  while (next) {
    assert.ok(!seen.has(next), 'a continuation must not loop');
    seen.add(next);
    const page = runQuery(D, next);
    assert.equal(page.ok, true, page.error);
    assert.ok(page.pagination, 'every budgeted reply describes its page');
    assert.equal(page.pagination.tokens, Math.ceil(JSON.stringify(page).length / 4), 'the estimate counts the complete reply, including continuation metadata');
    assert.ok(page.pagination.tokens <= budget || page.pagination.oversized === true, 'an over-budget indivisible value is disclosed');
    pages.push(page);
    assert.ok(pages.length <= possiblePages, 'the evidence walk makes progress');
    next = page.next?.query;
  }
  for (const [field, rows] of Object.entries(arrays(expected))) {
    assert.deepEqual(pages.flatMap(page => page[field] ?? []), rows, `${field}: every evidence value appears exactly once, in order`);
  }
  return pages;
}

test('saved structural queries page complete rows, nodes, edges and crossing witnesses losslessly', () => {
  const { D, entry } = graph();
  for (const query of [
    `deps "${entry}" depth all --imports --tests --runtime`,
    `order "${entry}" --imports --tests`,
    `trace "${entry}" IMPORTS --tests`,
  ]) {
    const expected = unlimited(D, query);
    assert.equal(expected.ok, true, expected.error);
    const pages = walk(D, query, 600, expected);
    assert.ok(pages.length > 1, `${query} requires multiple pages`);
    for (const page of pages) {
      assert.equal(page.tests, true, 'test inclusion survives every continuation');
      if (query.includes('--imports')) assert.equal(page.imports, true);
      if (query.includes('--runtime')) assert.equal(page.load, 'runtime');
    }
  }
});

test('search continuations reach every match without requiring --all', () => {
  const { D } = graph(40);
  const query = 'search src --files --path src';
  const expected = unlimited(D, query);
  assert.equal(expected.ok, true, expected.error);
  assert.equal(expected.rows.length, D.files.filter(f => f.id.startsWith('src/')).length);
  const pages = walk(D, query, 600, expected);
  assert.ok(pages.length > 1);
  assert.ok(pages.every(page => !page.next?.query?.includes('--all')));
});

test('an indivisible oversized witness stays whole and a one-token walk terminates', () => {
  const { D, entry } = graph(1);
  D.imports[0].lines = Array.from({ length: 100 }, (_, i) => i + 1);
  D.imports[0].count = D.imports[0].lines.length;
  const query = `path "${entry}" "src/節点-0.ts" --imports`;
  const expected = unlimited(D, query);
  assert.equal(expected.ok, true, expected.error);
  const pages = walk(D, query, 1, expected);
  assert.ok(pages.some(page => page.pagination.oversized === true));
  assert.deepEqual(pages.flatMap(page => page.rows ?? []).find(row => row.evidence)?.evidence.imports, D.imports[0].lines);
});

test('a continuation rejects a changed graph and a changed query instead of mixing answers', () => {
  const { D, entry } = graph();
  const query = `deps "${entry}" depth all --imports --tests`;
  const first = runQuery(D, `${query} --tokens 600`);
  assert.equal(first.ok, true, first.error);
  assert.ok(first.next?.query);
  const changed = structuredClone(D);
  changed.imports.pop();
  delete changed.fileEdges;
  computeMetrics(changed);
  const stale = runQuery(changed, first.next.query);
  assert.equal(stale.ok, false);
  assert.match(stale.error, /stale|changed|snapshot/i);
  const altered = runQuery(D, first.next.query.replace('--tests', ''));
  assert.equal(altered.ok, false);
  assert.match(altered.error, /query|continuation|cursor/i);
});

test('an empty query result terminates and invalid page budgets are refused', () => {
  const { D } = graph();
  const empty = runQuery(D, 'search nonexistent_98765 --tokens 600');
  assert.equal(empty.ok, true, empty.error);
  assert.deepEqual(empty.rows, []);
  assert.equal(empty.next?.query, undefined);
  for (const value of ['0', '-1', 'NaN', '1.5']) {
    const invalid = runQuery(D, `deps "src/entry space.ts" --tokens ${value}`);
    assert.equal(invalid.ok, false, value);
    assert.match(invalid.error, /tokens|budget|positive/i);
  }
});

test('large structural answers are bounded by default with an executable continuation', () => {
  const { D, entry } = graph(400);
  const reply = runQuery(D, `deps "${entry}" depth all --imports --tests`);
  assert.equal(reply.ok, true, reply.error);
  assert.ok(reply.next?.query, 'the default must not return a large answer in one unbounded payload');
  assert.ok(reply.pagination.hasMore);
});

test('browser snapshot hashes match UTF-8 SHA-256 across block boundaries', () => {
  const texts = ['', 'abc', '節点 and \ud83d\ude80', 'a'.repeat(55), 'a'.repeat(56), 'a'.repeat(64), 'abc'.repeat(1000)];
  for (const text of texts) assert.equal(sha256(text), createHash('sha256').update(text).digest('hex'));
});

test('context ranking continuations compose with delivery cursors without repeating ranked rows', () => {
  const target = `src/${'長'.repeat(10000)}.ts`;
  const D = {
    section: '/context-paging',
    files: ['src/entry.ts', target].map(id => ({ id, label: id, language: 'typescript' })),
    imports: [{ source: 'src/entry.ts', target, line: 1, lines: [1], confidence: 'high', load: 'eager' }],
    calls: [], symbols: [],
  };
  computeMetrics(D);
  let next = 'context src/entry.ts --tokens 1';
  const seen = new Set();
  const rows = [];
  let generic = false;
  while (next) {
    assert.ok(!seen.has(next), 'context and delivery cursors both advance');
    seen.add(next);
    generic ||= next.includes('--cursor');
    const page = runQuery(D, next);
    assert.equal(page.ok, true, page.error);
    rows.push(...page.rows);
    next = page.next?.query;
  }
  assert.ok(generic, 'a large context row also passes through the bounded delivery layer');
  assert.deepEqual(rows.map(row => row.id), ['src/entry.ts', target]);
});

function saved() {
  const base = tempDir('graph-query-pages-');
  const { D, entry } = graph(16);
  D.section = join(base, 'repo');
  for (const file of D.files) {
    const path = join(D.section, file.id);
    mkdirSync(join(path, '..'), { recursive: true });
    writeFileSync(path, 'export function sample() {}\n');
  }
  const out = join(base, 'result');
  mkdirSync(out);
  writeFileSync(join(out, 'data.json'), JSON.stringify(D));
  return { base, out, D, entry, env: { ...process.env, OCTOCODE_HOME: join(base, 'home') } };
}

test('CLI continuations survive separate processes and retain every structural witness', () => {
  const fixture = saved();
  const query = `order "${fixture.entry}" --imports --tests`;
  const expected = unlimited(fixture.D, query);
  const pages = [];
  const seen = new Set();
  let next = `${query} --tokens 600`;
  while (next) {
    assert.ok(!seen.has(next), 'CLI continuation advances');
    seen.add(next);
    const child = spawnSync(process.execPath, [join(commands, 'query.ts'), fixture.out, next, '--json'], { encoding: 'utf8', env: fixture.env, cwd: fixture.base });
    assert.equal(child.status, 0, child.stderr);
    const page = JSON.parse(child.stdout);
    assert.equal(page.ok, true, page.error);
    assert.equal(page.pagination.tokens, Math.ceil(JSON.stringify(page).length / 4), 'CLI freshness metadata is included in the delivered size estimate');
    assert.ok(page.pagination.tokens <= 600 || page.pagination.oversized === true);
    pages.push(page);
    next = page.next?.query;
  }
  assert.ok(pages.length > 1);
  for (const field of ['rows', 'nodes', 'edges', 'crossings']) assert.deepEqual(pages.flatMap(page => page[field] ?? []), expected[field], field);
});

test('stdio MCP continuations retain scope and complete every result collection', { timeout: 30000 }, async t => {
  const fixture = saved();
  const query = `order "${fixture.entry}" --imports --tests`;
  const expected = unlimited(fixture.D, query);
  const child = spawn(process.execPath, [join(commands, 'mcp.ts')], { cwd: fixture.base, env: fixture.env, stdio: ['pipe', 'pipe', 'ignore'] });
  t.after(() => child.kill());
  const pending = new Map();
  let id = 0;
  createInterface({ input: child.stdout }).on('line', line => {
    const reply = JSON.parse(line);
    pending.get(reply.id)?.(reply);
  });
  const ask = (method, params) => new Promise(resolve => {
    const current = ++id;
    pending.set(current, resolve);
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: current, method, params })}\n`);
  });
  await ask('initialize', { protocolVersion: '2025-06-18', capabilities: {} });
  const pages = [];
  const seen = new Set();
  let next = `${query} --tokens 600`;
  while (next) {
    assert.ok(!seen.has(next), 'MCP continuation advances');
    seen.add(next);
    const reply = await ask('tools/call', { name: 'query_graph', arguments: { result: fixture.out, query: next, format: 'json' } });
    assert.notEqual(reply.result.isError, true, reply.result.content[0].text);
    const page = JSON.parse(reply.result.content[0].text);
    assert.equal(page.pagination.tokens, Math.ceil(JSON.stringify(page).length / 4), 'MCP freshness metadata is included in the delivered size estimate');
    assert.ok(page.pagination.tokens <= 600 || page.pagination.oversized === true);
    pages.push(page);
    next = page.next?.query;
  }
  assert.ok(pages.length > 1);
  for (const field of ['rows', 'nodes', 'edges', 'crossings']) assert.deepEqual(pages.flatMap(page => page[field] ?? []), expected[field], field);
});

test('provider pagination ranks the complete top set once and replays without rebilling', async () => {
  const { D } = graph(RERANK + 4);
  const query = 'search src --files --provider';
  const provider = async args => {
    const request = JSON.parse(args[2]).queries[0];
    const keys = Object.keys(request.resources);
    assert.equal(keys.length, RERANK, 'the provider judges the global top set, not one delivery page');
    return { results: [{ data: { model: 'paging-test-provider', resources: Object.fromEntries(keys.map((key, i) => [key, { answers: { answers: { score: i === keys.length - 1 ? 3 : 0 } }, usage: { calls: 1 } }])) } }] };
  };
  const expected = await withProvider(unlimited(D, query), provider, { home: tempDir('graph-provider-expected-'), log() {} });
  const home = tempDir('graph-provider-pages-');
  let calls = 0;
  const call = async args => { calls++; return provider(args); };
  const pages = [];
  const seen = new Set();
  let next = `${query} --tokens 600`;
  let continuation;
  while (next) {
    assert.ok(!seen.has(next), 'provider continuation advances');
    seen.add(next);
    // A fresh graph object each time exercises a persisted receipt, not an
    // answer retained by a WeakMap from the preceding query object.
    const page = await withProvider(runQuery(structuredClone(D), next), call, { home, log() {} });
    assert.equal(page.ok, true, page.error);
    pages.push(page);
    next = page.next?.query;
    continuation ??= next;
  }
  assert.ok(pages.length > 1);
  assert.equal(calls, 1, 'one evaluation request for the entire evidence walk');
  assert.deepEqual(pages.flatMap(page => page.rows ?? []), expected.rows, 'page boundaries cannot change ranking or discard provider fields');
  const missing = await withProvider(runQuery(structuredClone(D), continuation), call, { home: tempDir('graph-provider-missing-'), log() {} });
  assert.equal(missing.ok, false, 'a missing receipt refuses replay');
  assert.match(missing.error, /receipt|replay|restart|expired/i);
  assert.equal(calls, 1, 'an unavailable receipt never silently bills the provider again');
});

test('provider continuations replay the frozen ranking across fresh processes', () => {
  const fixture = saved();
  const ledger = join(fixture.base, 'provider-calls.jsonl');
  const home = join(fixture.base, 'receipts');
  const source = `
import { appendFileSync, readFileSync } from 'node:fs';
import { runQuery } from ${JSON.stringify(new URL('../src/runtime/query.ts', import.meta.url).href)};
import { withProvider } from ${JSON.stringify(new URL('../src/runtime/search-provider.ts', import.meta.url).href)};
const [graphFile, query, home, ledger] = process.argv.slice(1);
const graph = JSON.parse(readFileSync(graphFile, 'utf8'));
const call = async args => {
  const resources = JSON.parse(args[2]).queries[0].resources;
  appendFileSync(ledger, JSON.stringify(Object.keys(resources)) + '\\n');
  return { results: [{ data: { model: 'process-test', resources: Object.fromEntries(Object.keys(resources).map((key, i) => [key, { answers: { answers: { score: i } }, usage: { calls: 1 } }])) } }] };
};
console.log(JSON.stringify(await withProvider(runQuery(graph, query), call, { home, log() {} })));
`;
  const rows = [];
  const seen = new Set();
  let next = 'search src --files --provider --tokens 600';
  while (next) {
    assert.ok(!seen.has(next));
    seen.add(next);
    const child = spawnSync(process.execPath, ['--input-type=module', '-e', source, join(fixture.out, 'data.json'), next, home, ledger], { encoding: 'utf8', env: fixture.env, cwd: fixture.base });
    assert.equal(child.status, 0, child.stderr);
    const page = JSON.parse(child.stdout);
    assert.equal(page.ok, true, page.error);
    rows.push(...page.rows);
    next = page.next?.query;
  }
  assert.ok(seen.size > 1);
  assert.equal(readFileSync(ledger, 'utf8').trim().split('\n').length, 1, 'fresh processes reuse the stored judgment');
  assert.equal(rows.length, fixture.D.files.filter(file => file.id.startsWith('src/')).length);
  assert.equal(new Set(rows.map(row => row.id)).size, rows.length);
  assert.ok(rows.every(row => row.provider?.model === 'process-test'));
});

test('query continuation binds offset, budget and evidence in one compact receipt', () => {
  const { D } = graph();
  const query = 'search src --tokens 500';
  const first = runQuery(D, query);
  assert.ok(first.next?.query);
  const cursor = first.next.query.split('--cursor ')[1];
  const offset = first.pagination.shown;
  assert.ok(cursor.length <= sha256('').length + String(offset).length + '2__'.length);
  assert.equal(runQuery(D, first.next.query).ok, true);
  for (const changed of [
    first.next.query.replace('--tokens 500', '--tokens 501'),
    first.next.query.replace(cursor, `2_${offset+1}${cursor.slice(2 + String(offset).length)}`),
  ]) {
    assert.equal(runQuery(D, changed).ok, false);
  }
});

test('a saved v1 page resumes the original offset after the cursor upgrade', async () => {
  const { pageResult } = await import('../src/runtime/paging/index.ts');
  const snapshot = { revision: 1 };
  const tokens = ['search', 'entry'];
  const result = { ok: true, text: tokens.join(' '), rows: [{ id: 'one' }, { id: 'two' }] };
  const digest = value => sha256(JSON.stringify(value));
  const budget = 512;
  const cursor = Buffer.from(JSON.stringify({
    v: 1, graph: digest(snapshot), query: digest(tokens), answer: digest(result), from: 1, budget,
  })).toString('base64url');
  const request = { tokens: budget, cursor, explicit: true };
  assert.deepEqual(pageResult(result, snapshot, request, tokens).rows, result.rows.slice(1));
  assert.throws(() => pageResult(result, {}, request, tokens), /stale/);
});

test('sizing probes copy only the winning evidence and isolate next metadata', async () => {
  const { pageResult } = await import('../src/runtime/paging/index.ts');
  const result = {
    ok: true,
    rows: Array.from({ length: 100 }, (_, id) => ({ id, detail: { nested: [id] } })),
    next: { read: { file: 'source.ts' } },
  };
  const page = pageResult(result, {}, { tokens: 500, explicit: true }, ['search', 'test']);
  assert.ok(page.next.query);
  page.next.read.file = 'changed';
  page.rows[0].detail.nested.push(42);
  assert.equal(result.next.read.file, 'source.ts');
  assert.deepEqual(result.rows[0].detail.nested, [0]);
});
