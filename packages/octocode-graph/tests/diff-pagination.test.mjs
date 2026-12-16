import assert from 'node:assert/strict';
import test from 'node:test';
import { pageDiff } from '../src/runtime/diff-delivery.ts';

const before = { section: '/repo', files: [{ id: 'old.ts' }] };
const after = { section: '/repo', files: [{ id: 'new.ts' }] };
const paths = {
  before: '/saved/before run/data.json',
  after: '/saved/after run/data.json',
};

function fixture(size = 25) {
  const rows = Array.from({ length: size }, (_, i) => ({
    source: `src/節点-${i}.ts`,
    target: 'src/entry.ts',
    before: { confidence: 'medium', lines: [i + 1, i + 2] },
    after: { confidence: 'high', lines: [i + 3, i + 4] },
    fields: ['confidence', 'lines'],
  }));
  return {
    summary: { filesAdded: size, filesRemoved: size },
    snapshots: {
      before: { root: '/repo', contentSha256: 'before' },
      after: { root: '/repo', contentSha256: 'after' },
    },
    coverage: {
      before: {
        uncoveredFiles: ['old-gap.ts'],
        fields: { declarations: true },
      },
      after: { uncoveredFiles: ['new-gap.ts'], fields: { declarations: true } },
      limitations: ['syntax evidence is not proof of runtime execution'],
    },
    review: [
      {
        kind: 'cycle',
        severity: 'high',
        text: 'cycle appeared',
        files: ['a.ts', 'b.ts'],
      },
    ],
    files: { added: rows.map(r => r.source), removed: ['old.ts'], renamed: [] },
    declarations: { added: rows, removed: [], changed: rows.slice(0, 2) },
    calls: {
      added: size,
      removed: 0,
      addedEdges: rows,
      removedEdges: [],
      changedEdges: rows.slice(0, 2),
    },
    imports: { added: [], removed: rows, changed: rows.slice(0, 2) },
    edges: { added: [], removed: [], reweighted: [], changed: rows },
    cycles: [
      {
        change: 'new',
        before: [],
        after: ['a.ts', 'b.ts'],
        added: ['a.ts', 'b.ts'],
        removed: [],
      },
    ],
    packages: { links: [], coupling: [] },
    reach: [],
    ranks: [],
    links: { broken: [], stale: [] },
  };
}

function collections(value, path = [], out = new Map()) {
  if (Array.isArray(value)) out.set(JSON.stringify(path), value);
  else if (value && typeof value === 'object')
    for (const [key, child] of Object.entries(value))
      collections(child, [...path, key], out);
  return out;
}
const get = (value, path) => path.reduce((parent, key) => parent[key], value);

function walk(diff, tokens) {
  let args = { ...paths, tokens };
  const expected = collections(diff),
    seen = new Set(),
    pages = [];
  const maxPages =
    [...expected.values()].reduce((n, rows) => n + rows.length, 0) + 1;
  while (args) {
    const page = pageDiff(diff, before, after, args);
    pages.push(page);
    assert.ok(page.pagination);
    assert.equal(
      page.pagination.tokens,
      Math.ceil(JSON.stringify(page).length / 4)
    );
    assert.ok(
      page.pagination.tokens <= tokens || page.pagination.oversized === true
    );
    assert.deepEqual(page.summary, diff.summary);
    if (!page.pagination.continuation) assert.deepEqual(page.snapshots, diff.snapshots);
    for (const side of ['before','after']) assert.equal(page.snapshots[side].contentSha256,diff.snapshots[side].contentSha256);
    assert.ok(
      pages.length <= maxPages,
      'each page advances by a complete evidence item'
    );
    if (!page.next) break;
    assert.equal(page.next.tool, 'diff_graph');
    assert.deepEqual(Object.keys(page.next.arguments).sort(), [
      'after',
      'before',
      'cursor',
      'format',
      'tokens',
    ]);
    assert.equal(page.next.arguments.format, 'json');
    assert.equal(page.next.arguments.before, paths.before);
    assert.equal(page.next.arguments.after, paths.after);
    assert.ok(!seen.has(page.next.arguments.cursor), 'no cursor repeats');
    seen.add(page.next.arguments.cursor);
    args = page.next.arguments;
  }
  for (const [path, rows] of expected)
    assert.deepEqual(
      pages.flatMap(page => get(page, JSON.parse(path))),
      rows,
      `${path} reconstructs every item exactly once`
    );
  return pages;
}

test('diff pages preserve nested collections, coverage gaps and complete evidence across executable continuations', () => {
  const pages = walk(fixture(), 600);
  assert.ok(pages.length > 1);
  assert.ok(pages.at(-1).pagination.hasMore === false);
});

test('an oversized indivisible diff item keeps all its nested witnesses and terminates', () => {
  const diff = fixture(1);
  diff.calls.addedEdges[0].after.lines = Array.from(
    { length: 100 },
    (_, i) => i + 1
  );
  const pages = walk(diff, 1);
  assert.ok(pages.every(page => page.pagination.oversized));
  assert.deepEqual(
    pages.flatMap(page => page.calls.addedEdges)[0].after.lines,
    diff.calls.addedEdges[0].after.lines
  );
});

test('diff cursors reject graph, diff, paths and budget changes', () => {
  const diff = fixture(),
    first = pageDiff(diff, before, after, { ...paths, tokens: 600 });
  assert.ok(first.next);
  const args = first.next.arguments;
  assert.throws(
    () => pageDiff(diff, { ...before, version: 2 }, after, args),
    /stale|changed/
  );
  assert.throws(
    () => pageDiff(diff, before, { ...after, version: 2 }, args),
    /stale|changed/
  );
  assert.throws(
    () =>
      pageDiff({ ...diff, summary: { filesAdded: 999 } }, before, after, args),
    /stale|changed/
  );
  assert.throws(
    () =>
      pageDiff(diff, before, after, { ...args, before: '/other/data.json' }),
    /cursor|query|changed/
  );
  assert.throws(
    () => pageDiff(diff, before, after, { ...args, tokens: 601 }),
    /cursor|budget/
  );
  assert.throws(
    () => pageDiff(diff, before, after, { ...args, cursor: 'invalid' }),
    /cursor/
  );
  for (const cursor of ['', 1, null])
    assert.throws(
      () => pageDiff(diff, before, after, { ...args, cursor }),
      /cursor/
    );
});

test('empty diffs end without continuation and invalid budgets are refused', () => {
  const diff = {
    summary: {},
    files: { added: [], removed: [], renamed: [] },
    review: [],
  };
  const result = pageDiff(diff, before, after, { ...paths, tokens: 600 });
  assert.equal(result.pagination.total, 0);
  assert.equal(result.pagination.hasMore, false);
  assert.equal(result.next, undefined);
  for (const tokens of [0, -1, NaN, 0.5, Infinity])
    assert.throws(
      () => pageDiff(diff, before, after, { ...paths, tokens }),
      /tokens|budget|positive/
    );
});

test('large diffs page by default while a small unpaged diff retains its shape', () => {
  const diff = fixture(150);
  const first = pageDiff(diff, before, after, paths);
  assert.ok(first.next);
  assert.ok(first.pagination.hasMore);
  const small = {
    summary: {},
    review: [],
    files: { added: [], removed: [], renamed: [] },
  };
  assert.deepEqual(pageDiff(small, before, after, paths), small);
});

test('small budgets spend continuation bytes on evidence and retain first-page context', () => {
  const diff = fixture(18);
  for (const side of ['before', 'after']) {
    diff.coverage[side].coverage = { isPartial: true, note: 'A long inventory note. '.repeat(42), partialReasons:['unprobed'] };
    diff.snapshots[side].stitchedSnapshot = { root:'/workspace/'.repeat(16), isPartial:true };
  }
  const pages = walk(diff, 1024);
  assert.ok(pages.length < 14, `${pages.length} pages repeat fixed metadata`);
  assert.equal(pages[0].coverage.before.coverage.note, diff.coverage.before.coverage.note);
  for (const page of pages.slice(1)) {
    assert.equal(page.pagination.continuation, true);
    assert.equal(page.coverage.before.coverage.isPartial, true);
    assert.equal(page.coverage.before.coverage.note, undefined);
  }
});

test('compact pages accept previous JSON cursors and keep zero counts on page one', () => {
  const diff = fixture(18);
  diff.summary.callsAdded = 0;
  diff.coverage.scopeWarning = 'Only shared scope';
  diff.coverage.before.note = 'inventory '.repeat(220);
  const first = pageDiff(diff, before, after, { ...paths, tokens: 768 });
  assert.equal(first.summary.callsAdded,0);
  const args = first.next.arguments;
  const [version,identity,from,budget] = args.cursor.split('.');
  assert.equal(version,'2');
  const cursor = Buffer.from(JSON.stringify({v:1, identity, from:Number(from), budget:Number(budget)})).toString('base64url');
  const second = pageDiff(diff,before,after,{...args,cursor});
  assert.deepEqual(second,pageDiff(diff,before,after,args));
  assert.equal(second.pagination.continuation,true);
  assert.equal(second.coverage.scopeWarning,diff.coverage.scopeWarning);
  assert.equal(second.summary.callsAdded,undefined);
  assert.equal(second.summary.filesAdded,18);
  assert.throws(()=>pageDiff(diff,before,after,{...args,cursor:`2.${identity}.99999999999999999.768`}),/invalid diff cursor/);
});
