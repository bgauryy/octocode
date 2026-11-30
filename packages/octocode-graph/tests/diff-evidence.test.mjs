import assert from 'node:assert/strict';
import test from 'node:test';
import { diffGraphs, formatDiff, renames } from '../src/runtime/diff.ts';

const declaration = (extra = {}) => ({
  id: 'a.ts#run',
  file: 'a.ts',
  name: 'run',
  kind: 'function',
  exported: true,
  params: 'x: string',
  returns: 'number',
  line: 2,
  endLine: 5,
  calls: 1,
  ...extra,
});
const edge = (extra = {}) => ({
  source: 'a.ts#run',
  target: 'b.ts#work',
  line: 3,
  lines: [3],
  count: 1,
  confidence: 'high',
  resolution: ['import'],
  via: 'graph',
  test: false,
  ...extra,
});
const graph = (extra = {}) => ({
  section: '/base',
  files: [{ id: 'a.ts' }, { id: 'b.ts' }],
  symbols: [declaration()],
  calls: [edge()],
  imports: [],
  fileEdges: [],
  ...extra,
});

test('extension rename matching is bijective on both sides', () => {
  assert.deepEqual(renames(['x.js', 'x.ts'], ['x.mjs']), []);
});

test('saved declarations expose signature and export changes with both locations', () => {
  const before = graph();
  const after = graph({
    symbols: [
      declaration({
        params: 'x: number',
        exported: false,
        line: 20,
        endLine: 23,
      }),
    ],
  });
  const d = diffGraphs(before, after);
  assert.deepEqual(d.declarations.changed[0].fields, ['exported', 'params']);
  assert.equal(d.declarations.changed[0].before.line, 2);
  assert.equal(d.declarations.changed[0].after.line, 20);
  assert.ok(d.review.some(row => row.kind === 'declaration'));
  assert.doesNotMatch(formatDiff(d), /Nothing to review/);
});

test('root relocation and line shifts preserve declaration and call relation identity', () => {
  const d = diffGraphs(
    graph(),
    graph({
      section: '/head',
      symbols: [declaration({ line: 12, endLine: 15 })],
      calls: [edge({ line: 13, lines: [13] })],
    })
  );
  assert.deepEqual(d.declarations, { added: [], removed: [], changed: [] });
  assert.equal(d.calls.added, 0);
  assert.equal(d.calls.removed, 0);
  assert.deepEqual(d.calls.changedEdges, []);
  assert.equal(d.snapshots.before.root, '/base');
  assert.equal(d.snapshots.after.root, '/head');
  assert.notEqual(
    d.snapshots.before.contentSha256,
    d.snapshots.after.contentSha256
  );
});

test('call relation additions removals and evidence changes retain every witness', () => {
  const old = edge();
  const changed = edge({
    count: 2,
    lines: [3, 9],
    via: 'both',
    resolution: ['import', 'lsp'],
  });
  const added = edge({ source: 'a.ts#new', lines: [7, 8], count: 2 });
  const gone = edge({ target: 'b.ts#removed', lines: [11, 12], count: 2 });
  const d = diffGraphs(
    graph({ calls: [old, gone] }),
    graph({ calls: [changed, added] })
  );
  assert.equal(d.calls.added, 1);
  assert.equal(d.calls.removed, 1);
  assert.deepEqual(d.calls.addedEdges, [added]);
  assert.deepEqual(d.calls.removedEdges, [gone]);
  assert.deepEqual(d.calls.changedEdges[0].before, old);
  assert.deepEqual(d.calls.changedEdges[0].after, changed);
  assert.deepEqual(d.calls.changedEdges[0].fields, [
    'count',
    'resolution',
    'via',
  ]);
  assert.ok(d.review.some(row => row.kind === 'call'));
});

test('equal-weight dependency load and confidence transitions remain visible', () => {
  const dep = {
    source: 'a.ts',
    target: 'b.ts',
    weight: 1,
    imports: 1,
    calls: 0,
    test: false,
    strong: true,
    load: 'eager',
  };
  const imp = edge({
    source: 'a.ts',
    target: 'b.ts',
    kindLines: { 'static-import': [3] },
    loads: { 'static-import': 'eager' },
  });
  const changed = {
    ...imp,
    kindLines: { 'dynamic-import': [7] },
    loads: { 'dynamic-import': 'deferred' },
    line: 7,
    lines: [7],
  };
  const d = diffGraphs(
    graph({ fileEdges: [dep], imports: [imp] }),
    graph({
      fileEdges: [{ ...dep, strong: false, load: 'deferred' }],
      imports: [changed],
    })
  );
  assert.equal(d.edges.reweighted.length, 0);
  assert.deepEqual(d.edges.changed[0].fields, ['load', 'strong']);
  assert.deepEqual(d.imports.changed[0].before, imp);
  assert.deepEqual(d.imports.changed[0].after, changed);
  assert.ok(d.review.some(row => row.kind === 'dependency'));
});

test('snapshot identity and saved evidence coverage disclose content and rename limits', () => {
  const before = graph({
    snapshot: {
      id: 'native-base',
      root: '/base',
      isPartial: true,
      partialReasons: ['unresolved'],
    },
    uncoveredFiles: ['unread.ts'],
  });
  const d = diffGraphs(before, graph());
  assert.match(d.snapshots.before.contentSha256, /^[a-f0-9]{64}$/);
  assert.equal(d.snapshots.before.nativeSnapshot.id, 'native-base');
  assert.deepEqual(d.coverage.before.uncoveredFiles, ['unread.ts']);
  assert.equal(d.coverage.before.fields.declarations, false);
  assert.ok(d.coverage.limitations.some(note => /body|content/.test(note)));
  assert.ok(d.coverage.limitations.some(note => /heuristic/.test(note)));
  assert.equal(
    d.snapshots.before.contentSha256,
    diffGraphs(structuredClone(before), graph()).snapshots.before.contentSha256
  );
});

test('missing evidence is not treated as an empty snapshot', () => {
  const d = diffGraphs({ section: '/old' }, graph());
  assert.deepEqual(d.declarations, { added: [], removed: [], changed: [] });
  assert.equal(d.calls.added, 0);
  assert.deepEqual(d.imports, { added: [], removed: [], changed: [] });
});

test('import line relocation and resolution order do not manufacture semantic changes', () => {
  const imp = edge({
    source: 'a.ts',
    target: 'b.ts',
    kindLines: { 'static-import': [3, 5] },
    count: 2,
    resolution: ['a', 'b'],
  });
  const next = {
    ...imp,
    line: 13,
    lines: [13, 15],
    kindLines: { 'static-import': [13, 15] },
    resolution: ['b', 'a'],
  };
  const d = diffGraphs(graph({ imports: [imp] }), graph({ imports: [next] }));
  assert.deepEqual(d.imports, { added: [], removed: [], changed: [] });
});

test('declaration additions removals and ambiguous keys preserve whole recorded rows', () => {
  const old = declaration({ id: 'a.ts#gone', name: 'gone' });
  const added = declaration({ id: 'a.ts#new', name: 'new' });
  const d = diffGraphs(graph({ symbols: [old] }), graph({ symbols: [added] }));
  assert.deepEqual(d.declarations.removed, [old]);
  assert.deepEqual(d.declarations.added, [added]);
  const duplicate = diffGraphs(
    graph({
      symbols: [declaration(), declaration({ params: 'second: number' })],
    }),
    graph()
  );
  assert.equal(duplicate.declarations.removed.length, 2);
  assert.equal(duplicate.declarations.added.length, 1);
  assert.equal(duplicate.declarations.changed.length, 0);
});

test('text carries full call evidence and limitations', () => {
  const d = diffGraphs(
    graph(),
    graph({ calls: [edge({ count: 2, lines: [3, 77], via: 'both' })] })
  );
  const text = formatDiff(d);
  assert.match(text, /"lines":\[3,77\]/);
  assert.match(text, /body-only/);
  assert.match(text, /contentSha256/);
});

test('stitched snapshot labels and renamed dependency witnesses retain their provenance', () => {
  const dep = {
    source: 'a.js',
    target: 'b.ts',
    weight: 1,
    imports: 1,
    calls: 0,
    test: false,
    strong: true,
    load: 'eager',
  };
  const d = diffGraphs(
    graph({
      files: [{ id: 'a.js' }, { id: 'b.ts' }],
      fileEdges: [dep],
      snapshot: { id: 'whole', root: '/base', isPartial: false },
    }),
    graph({ fileEdges: [{ ...dep, source: 'a.ts', load: 'deferred' }] })
  );
  assert.equal(d.edges.changed[0].before.source, 'a.js');
  assert.equal(d.edges.changed[0].after.source, 'a.ts');
  assert.equal(d.snapshots.before.stitchedSnapshot.id, 'whole');
  assert.equal(d.snapshots.before.nativeSnapshot, undefined);
});

test('missing baseline collections cannot manufacture file dependency cycle package or rank changes', () => {
  const head = graph({
    files: [
      { id: 'a.ts', chunk: 'a', metrics: { pagerank: 2, betweenness: 1 } },
      { id: 'b.ts', chunk: 'b', metrics: { pagerank: 1, betweenness: 2 } },
    ],
    fileEdges: [
      {
        source: 'a.ts',
        target: 'b.ts',
        weight: 1,
        imports: 1,
        calls: 0,
        test: false,
        strong: true,
        load: 'eager',
      },
    ],
    metrics: {
      cycles: [{ members: ['a.ts', 'b.ts'] }],
      packages: [{ chunk: 'a', ca: 0, ce: 1, instability: 1 }],
    },
    links: [],
    unresolvedLinks: [
      { source: 'readme.md', line: 1, text: 'a', reason: 'no-such-file' },
    ],
  });
  for (const d of [
    diffGraphs({ section: '/base' }, head),
    diffGraphs(head, { section: '/base' }),
  ]) {
    assert.deepEqual(d.files, { added: [], removed: [], renamed: [] });
    assert.deepEqual(d.edges, {
      added: [],
      removed: [],
      reweighted: [],
      changed: [],
    });
    assert.deepEqual(d.cycles, []);
    assert.deepEqual(d.packages, { links: [], coupling: [] });
    assert.deepEqual(d.reach, []);
    assert.deepEqual(d.ranks, []);
    assert.deepEqual(d.links, { broken: [], stale: [] });
    assert.deepEqual(d.review, []);
    assert.ok(d.coverage.unavailableComparisons.includes('files'));
    assert.ok(d.coverage.unavailableComparisons.includes('cycles'));
    assert.ok(d.coverage.unavailableComparisons.includes('packages.coupling'));
  }
});

test('optional signature evidence changes disclose export uncertainty without losing annotation changes', () => {
  const old = declaration();
  delete old.params;
  delete old.returns;
  const d = diffGraphs(graph({ symbols: [old] }), graph());
  assert.deepEqual(d.declarations.changed[0].fields, ['params', 'returns']);
  assert.deepEqual(d.declarations.changed[0].uncertainFields, [
    'params',
    'returns',
  ]);
  assert.ok(d.coverage.uncertainFields.includes('declarations.params'));
  assert.ok(d.coverage.uncertainFields.includes('declarations.returns'));
  const known = diffGraphs(
    graph(),
    graph({ symbols: [declaration({ params: '', returns: '' })] })
  );
  assert.deepEqual(known.declarations.changed[0].fields, ['params', 'returns']);
});

test('partially missing ranking metrics do not manufacture top rank entry', () => {
  const d = diffGraphs(
    graph({
      files: [
        { id: 'a.ts' },
        { id: 'b.ts', metrics: { pagerank: 1, betweenness: 2 } },
      ],
    }),
    graph({
      files: [
        { id: 'a.ts', metrics: { pagerank: 3, betweenness: 4 } },
        { id: 'b.ts', metrics: { pagerank: 1, betweenness: 2 } },
      ],
    })
  );
  assert.deepEqual(d.ranks, []);
  assert.ok(d.coverage.unavailableComparisons.includes('ranks.pagerank'));
});

test('declaration families and missing import kind evidence remain comparable only where supported', () => {
  const old = graph({
    declarations: [
      declaration(),
      declaration({ id: 'a.ts#private', name: 'private' }),
    ],
  });
  const head = graph();
  assert.deepEqual(diffGraphs(old, head).declarations, {
    added: [],
    removed: [],
    changed: [],
  });
  const imp = edge({ source: 'a.ts', target: 'b.ts' });
  const d = diffGraphs(
    graph({ imports: [imp] }),
    graph({
      imports: [
        {
          ...imp,
          kindLines: { 'static-import': [3] },
          loads: { 'static-import': 'eager' },
        },
      ],
    })
  );
  assert.deepEqual(d.imports.changed[0].uncertainFields, ['kinds', 'loads']);
  assert.ok(d.coverage.uncertainFields.includes('imports.loads'));
});
