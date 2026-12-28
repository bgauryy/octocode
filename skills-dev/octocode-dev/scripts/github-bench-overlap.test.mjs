import assert from 'node:assert/strict';
import test from 'node:test';
import { measure } from '../../../packages/octocode-benchmark/scripts/overlap.mjs';

const ref = 'a'.repeat(40);
const parent = 'b'.repeat(40);
const query = { owner: 'private', repo: 'repo', path: 'secret', ref };
function call(queries, reply, tool = 'ghGetFileContent') {
  return {
    type: 'item.completed',
    item: {
      type: 'mcp_tool_call',
      status: 'completed',
      server: 'source',
      tool,
      arguments: { queries },
      result: { content: [{ text: JSON.stringify(reply) }] },
    },
  };
}
const read = (content, overrides = {}) =>
  call([{ ...query, ...overrides }], { data: { content } });

test('only repeated exact runs on the same source count, including hoisted batch pins', () => {
  const row = measure([
    read('1:a\n2:b\n--\n5:c'),
    call([{ ...query, ref: 'main', view: 'content' }, query], {
      shared: { data: { commitSha: ref } },
      results: [
        { index: 0, data: { hits: '[hits]\n1:header\n--\n1:a\n2:b' } },
        { index: 1, data: { content: '2:b\n3:d' } },
      ],
    }),
    read('1:a\n2:b', { ref: parent }),
    read('1:a\n2:b', { repo: 'other' }),
    read('1:a\n2:b', { path: 'other' }),
  ]);
  assert.equal(row.uniqueLines, 10);
  assert.equal(row.spans, 7);
  assert.equal(row.exactRereads, 1);
  assert.equal(row.overlappingLines, 3);
  assert.equal(row.contentView, 1);
  assert.ok(Object.values(row).every(Number.isSafeInteger));
});
test('exclude unknown and minified coordinates, count requested views independently', () => {
  const row = measure([
    read('1:a', { ref: 'main' }),
    read('1:a\n1:b'),
    call([{ ...query, view: 'auto' }], {
      data: { minified: true, content: '1:a' },
    }),
    read('1:a', { view: 'symbols' }),
  ]);
  assert.equal(row.unresolvedReads, 2);
  assert.equal(row.minified, 1);
  assert.equal(row.autoView, 1);
  assert.equal(row.symbolsView, 1);
  assert.equal(row.uniqueLines, 0);
});
test('honor renames, signs and context, exclude incomplete patches and unverified PR bases', () => {
  const file = {
    path: query.path,
    previousPath: 'old',
    patch: '@@ -2,2 +4,2 @@\n context\n-before\n+after',
  };
  const history = data => call([query], { data }, 'ghGetHistoryItem');
  const trace = [
    read('2:a\n3:b', { ref: parent, path: 'old' }),
    read('4:a\n5:b'),
    history({
      pullRequests: [
        { headCommitSha: ref, baseCommitSha: parent, files: [file] },
      ],
    }),
  ];
  assert.equal(measure(trace).patchOverlap, 2);
  const row = measure([
    ...trace,
    history({
      commitSha: ref,
      parentCommitShas: [parent],
      files: [file, { ...file, patch: '@@ -1 +1 @@\n-x' }],
    }),
  ]);
  assert.equal(row.patchOverlap, 4);
  assert.equal(row.patchLines, 4);
  assert.equal(row.unresolvedPatches, 2);
});

test('join the MCP line gutters for context and changes on the correct side', () => {
  const history = patch =>
    call(
      [query],
      {
        data: {
          commitSha: ref,
          parentCommitShas: [parent],
          files: [{ path: query.path, patch }],
        },
      },
      'ghGetHistoryItem'
    );
  const trace = [
    read('4-before\n5:hit\n6-after'),
    read('2:old', { ref: parent }),
    history('@@ -2,2 +4,3 @@ fn\n2 -old\n4 +before\n5 +hit\n6  after'),
  ];
  const row = measure(trace);
  assert.equal(row.uniqueLines, 4);
  assert.equal(row.patchLines, 5);
  assert.equal(row.patchOverlap, 4);
  assert.equal(row.unresolvedReads + row.unresolvedPatches, 0);
  assert.equal(
    measure([history('@@ -2 +4 @@\n3 -old\n4 +new')]).unresolvedPatches,
    1
  );
});

test('shared file scope identifies the same evidence as full rows', () => {
  const { owner, repo, path } = query;
  const batch = call([{ path }, { path: 'another' }], {
    results: [
      { index: 0, data: { content: '1:a' } },
      { index: 1, data: { content: '1:b' } },
    ],
  });
  Object.assign(batch.item.arguments, { owner, repo, ref });
  const row = measure([read('1:a'), batch]);
  assert.equal(row.uniqueLines, 2);
  assert.equal(row.exactRereads, 1);
  assert.equal(row.unresolvedReads, 0);
});

test('file tables and shared PR fields preserve patch coordinates per repository', () => {
  const patch = '@@ -0,0 +4,1 @@\n4 +new';
  const files = {
    columns: ['path', 'patch', 'fullPatchChars'],
    shared: { status: 'added' },
    rows: [
      [query.path, patch],
      ['another', patch, patch.length],
    ],
  };
  const queries = [query, { ...query, repo: 'fork' }];
  const trace = (shared, prs) =>
    measure([
      read('4:new'),
      call(
        queries,
        {
          shared,
          results: prs.map((pr, index) => ({
            index,
            data: { pullRequests: [pr] },
          })),
        },
        'ghGetHistoryItem'
      ),
    ]);
  const compressed = trace(
    { pullRequest: { headCommitSha: ref, number: 1 } },
    queries.map(() => ({ files }))
  );
  const full = trace(
    {},
    queries.map(() => ({
      headCommitSha: ref,
      number: 1,
      files: [
        { path: query.path, patch },
        { path: 'another', patch },
      ],
    }))
  );
  assert.equal(full.patchLines, 4);
  assert.equal(full.patchOverlap, 1);
  assert.deepEqual(compressed, full);
});
