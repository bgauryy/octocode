import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  capture,
  compare,
  repeatVerified,
} from '../../../packages/octocode-benchmark/scripts/navigation.mjs';

const page = {
  data: {
    files: [
      {
        path: 'b.ts',
        declarations: ['2-5:function run', '3-4:function inner', '8:constant'],
      },
      { path: 'a.ts', declarations: ['1-3:function'] },
      { path: 'b.ts', declarations: ['6-7:function next'] },
    ],
  },
};

test('selection belongs to one delivered page and source version', () => {
  const first = capture(page, 'revision');
  const second = capture(page, 'revision');
  const choice = { fromResult: first.fromResult, locations: [1, 2, 3] };
  assert.deepEqual(first.resolve(choice, 'revision').queries, [
    {
      path: 'b.ts',
      ranges: [
        { startLine: 3, endLine: 4 },
        { startLine: 8, endLine: 8 },
      ],
    },
    { path: 'a.ts', ranges: [{ startLine: 1, endLine: 3 }] },
  ]);
  assert.throws(() => second.resolve(choice, 'revision'), /origin/);
  assert.throws(() => first.resolve(choice, 'edited'), /stale/);
  for (const locations of [[], [0, -1], [5], [0.5], ['0']])
    assert.throws(
      () => first.resolve({ ...choice, locations }, 'revision'),
      /location/
    );
});

test('warm replay rejects changed evidence even at identical byte length', async () => {
  const invoke = async () => ({ data: { content: 'A' } });
  const run = call => call('localFetch', { queries: [{ path: 'a.ts' }] });
  const sample = await repeatVerified(invoke, run);
  assert.equal(sample.first.calls, 1);
  assert.equal(sample.warm.replyBytes, sample.first.replyBytes);
  const replies = ['A', 'B'];
  await assert.rejects(
    repeatVerified(async () => ({ data: { content: replies.shift() } }), run),
    /warm replay/
  );
  const workers = [101, 102];
  await assert.rejects(
    repeatVerified(invoke, run, () => workers.shift()),
    /warm server changed/
  );
});

test('nested, repeated and adjacent declarations share an exact read', () => {
  const p = capture(page, 'v');
  const selection = { fromResult: p.fromResult, locations: [1, 4, 0, 1] };
  assert.deepEqual(p.resolve(selection, 'v').queries, [
    { path: 'b.ts', ranges: [{ startLine: 2, endLine: 7 }] },
  ]);
  assert.throws(() =>
    capture({ ...page, next: { input: { cursor: 'more' } } }, 'v')
  );
});

test('charging for a choice includes its origin and every displayed location', () => {
  const { shown, fromResult } = capture(page, 'v');
  assert.equal(shown.fromResult, fromResult);
  const delivered = shown.data.files.flatMap(file => file.declarations);
  assert.deepEqual(
    delivered,
    page.data.files
      .flatMap(file => file.declarations)
      .map((text, i) => `[${i}] ${text}`)
  );
  assert(
    Buffer.byteLength(JSON.stringify(shown)) >
      Buffer.byteLength(JSON.stringify(page))
  );
});

test('a complete search cannot hide a damaged or partial read', async () => {
  const files = [
    ['tax.ts', '1:export function tax(net: number) {'],
    ['total.ts', '2:  return net + tax(net); (in 0)'],
    ['unused.ts', '2:  return "tax"; (in 0)'],
  ].map(([path, hit]) => ({
    path,
    matches: [hit],
    declarations: ['1-3:function'],
  }));
  const searchPage = {
    data: { files, matchCount: files.length, matchedFiles: files.length },
  };
  const compareWith = reply =>
    compare(
      async tool => (tool === 'localSearch' ? searchPage : reply),
      () => 'fixture'
    );
  for (const metadata of [
    { coverage: { state: 'partial' } },
    { coverage: { state: 'error' } },
    { shared: { data: { isPartial: true } } },
    { status: 'error' },
  ]) {
    await assert.rejects(
      compareWith({ ...metadata, data: { content: '1:wrong' } }),
      /complete page/
    );
  }
  await assert.rejects(
    compareWith({ data: { content: '1:wrong' } }),
    /source mismatch for tax.ts/
  );
  await assert.rejects(
    compareWith({
      results: [{ index: 0, data: {}, next: { input: { cursor: 'more' } } }],
    }),
    /complete page/
  );
  files.at(-1).matches = [];
  await assert.rejects(compareWith({}), /search evidence/);
});
