import assert from 'node:assert/strict';
import test from 'node:test';
import {
  missedSiteReasons,
  collectQuery,
  runRow,
  workflowResult,
} from './battery.mjs';

test('unresolved file-scope sites use from when native output omits the duplicate path', () => {
  const result = missedSiteReasons({
    dir: 'src',
    probe: 'FromStrings',
    missed: ['labels.go', 'file#part.go'],
    kept: [
      { file: 'labels.go', line: 7 },
      { file: 'labels.go', line: 11 },
      { file: 'file#part.go', line: 3 },
    ],
    unresolvedRows: [
      {
        from: 'src/labels.go',
        targetName: 'labels.FromStrings',
        line: 7,
        reason: 'external-package',
      },
      {
        from: 'src/labels.go#run',
        path: 'src/labels.go',
        targetName: 'labels.FromStrings',
        line: 11,
        reason: 'not-declared-in-repo',
      },
      {
        from: 'src/file#part.go',
        targetName: 'labels.FromStrings',
        line: 3,
        reason: 'external-package',
      },
    ],
  });
  assert.deepEqual(
    result.map(({ file, line, reason }) => ({ file, line, reason })),
    [
      { file: 'labels.go', line: 7, reason: 'external-package' },
      { file: 'labels.go', line: 11, reason: 'not-declared-in-repo' },
      { file: 'file#part.go', line: 3, reason: 'external-package' },
    ]
  );
});

test('unresolved rows with neither source location fail explicitly instead of disappearing', () => {
  assert.throws(
    () =>
      missedSiteReasons({
        dir: '.',
        probe: 'call',
        missed: ['x.go'],
        kept: [{ file: 'x.go', line: 1 }],
        unresolvedRows: [{ targetName: 'call', line: 1, reason: 'unknown' }],
      }),
    /unresolved row.*path.*from/
  );
});

test('query collection restores shared fields, row fragments and hoisted edge sources across all pages', async () => {
  const first = {
    shared: { data: { graph: { id: 'snapshot' } } },
    results: [
      {
        index: 0,
        data: {
          from: 'src/file.js',
          rows: [
            { targetName: 'target', line: 1, reason: 'unknown', notes: ['a'] },
          ],
          pagination: { total: 2 },
        },
        rowPart: { part: 1, of: 2 },
      },
    ],
    next: { tool: 'graphQuery', input: { cursor: 'part2' } },
  };
  const second = {
    shared: { data: { graph: { id: 'snapshot' } } },
    results: [
      {
        index: 0,
        data: {
          from: 'src/file.js',
          rows: [
            { notes: ['b'] },
            { targetName: 'target', line: 2, reason: 'unknown', notes: ['c'] },
          ],
          pagination: { total: 2 },
        },
        rowPart: {
          part: 2,
          of: 2,
          continues: { array: '/data/rows', index: 0 },
        },
      },
    ],
  };
  const inputs = [];
  const r = await collectQuery(
    { queries: [{ operation: 'unresolved' }] },
    async (tool, input) => {
      inputs.push(input);
      return structuredClone(input.cursor ? second : first);
    },
    { collectionPaths: ['/data/rows', '/data/rows/*/notes'] }
  );
  assert.equal(inputs.length, 2);
  assert.equal(r.pages, 2);
  assert.equal(r.pagesComplete, true);
  assert.deepEqual(r.rows, [
    {
      from: 'src/file.js',
      targetName: 'target',
      line: 1,
      reason: 'unknown',
      notes: ['a', 'b'],
    },
    {
      from: 'src/file.js',
      targetName: 'target',
      line: 2,
      reason: 'unknown',
      notes: ['c'],
    },
  ]);
});

test('a dirty tracked clone refuses before any native graph call and ignores untracked outputs', async () => {
  const calls = [];
  const r = await runRow(
    {
      lang: 'fixture',
      repo: '.',
      dir: '.',
      probe: 'f',
      ext: ['js'],
      exclude: [],
    },
    {
      bin: '/nonexistent-native-must-not-run',
      binary: {},
      repos: process.cwd(),
      readGit: (_cwd, args) => {
        calls.push(args);
        return args[0] === 'rev-parse' ? 'a'.repeat(40) : ' M tracked.js\n';
      },
    }
  );
  assert.match(r.error, /dirty tracked/);
  assert.deepEqual(r.calls, []);
  assert.deepEqual(calls[1], ['status', '--porcelain', '--untracked-files=no']);
});

test('incomplete or looping continuations are reported as incomplete evidence', async () => {
  for (const next of [
    undefined,
    { tool: 'graphQuery', input: { cursor: 'repeat' } },
  ]) {
    const r = await collectQuery(
      { queries: [{ operation: 'find' }] },
      async () => ({
        results: [
          {
            index: 0,
            data: {
              graph: { id: 'g' },
              rows: [{ id: 'one' }],
              pagination: { total: 3 },
            },
          },
        ],
        ...(next && { next }),
      }),
      { collectionPaths: ['/data/rows'] }
    );
    assert.equal(r.pagesComplete, false);
    assert.ok(r.errors.length);
    assert.match(r.errors[0], /continuation|count|incomplete/i);
  }
});

test('workflow smoke receipts preserve executable continuations and disclose unread scope', () => {
  const response = { tool: 'graphQuery', input: { cursor: 'next-response' } },
    evidence = {
      witnesses: { tool: 'graphQuery', input: { cursor: 'more-witnesses' } },
    };
  const r = workflowResult({
    ms: 2,
    exit: 0,
    error: null,
    next: response,
    data: { rows: [{ id: 'one' }], pagination: { total: 9 }, next: evidence },
  });
  assert.equal(r.scope, 'first-response-smoke');
  assert.equal(r.shown, 1);
  assert.equal(r.unreadRows, 8);
  assert.deepEqual(r.next, { response, collections: evidence });
});
