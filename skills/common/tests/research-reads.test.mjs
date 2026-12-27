import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { planReads } from '../../octocode-research/scripts/plan-reads.mjs';

const skill = new URL('../../octocode-research/', import.meta.url);
const script = fileURLToPath(new URL('scripts/plan-reads.mjs', skill));
const source = { owner: 'example', repo: 'code', commitSha: 'a'.repeat(40), path: 'lib.ts' };
const plan = input => JSON.parse(execFileSync(process.execPath, [script], { input: JSON.stringify(input) }));

test('the research planner produces the executable GitHub example from overlapping and verified spans', () => {
  const guide = readFileSync(new URL('references/tool-flow-carry.md', skill), 'utf8');
  const example = guide.match(/octocode-mcp ghGetFileContent '(\{.*\})'/);
  assert.ok(example, 'provide a runnable example in the shared MCP and CLI guide');
  const expected = JSON.parse(example[1]);
  const readme = readFileSync(new URL('README.md', skill), 'utf8');
  const stdin = readme.match(/node scripts\/plan-reads\.mjs <<'JSON'\n(.*)\nJSON/);
  assert.ok(stdin, 'provide a runnable planner example');
  assert.deepEqual(plan(JSON.parse(stdin[1])), [expected]);
  const { owner, repo, ref: commitSha, path, view } = expected.queries[0];
  assert.equal(view, 'content');
  const file = { owner, repo, commitSha, path };
  assert.deepEqual(plan({ files: [
    { ...file, want: [[7, 8], [3, 7]] },
    { ...file, want: [[15, 15]], verified: [[5, 6]] },
  ] }), [expected]);
});

test('each unread line appears exactly once even when a verified span crosses several gaps', () => {
  const lines = [1, 2, 3, 4, 5, 6, 7];
  const want = [[7, 7], [3, 4], [1, 1], [4, 5]];
  for (const first of lines) {
    for (const last of lines.slice(first - 1)) {
      const calls = planReads({ files: [{ ...source, want, verified: [[first, last]] }], maxRanges: 1, maxQueries: 1 });
      const actual = calls.flatMap(c => c.queries.flatMap(q =>
        q.ranges.flatMap(r => lines.filter(n => n >= r.startLine && n <= r.endLine))));
      assert.deepEqual(actual, [1, 3, 4, 5, 7].filter(n => n < first || n > last));
    }
  }
});

test('verified coverage stays within its repository, revision and path', () => {
  const row = { ...source, want: [[1, 5]] };
  const others = [{ owner: 'other' }, { repo: 'different' }, { path: 'LIB.ts' }, { commitSha: 'b'.repeat(40) }];
  const files = [{ ...row, verified: row.want }, ...others.map(change => ({ ...row, ...change }))];
  const calls = plan({ files, maxQueries: 2 });
  assert.deepEqual(calls.map(c => c.queries.length), [2, 2]);
  assert.deepEqual(calls.flatMap(({ queries, ...scope }) => queries.map(q => ({ ...scope, ...q }))), files.slice(1).map(({ owner, repo, commitSha, path }) => ({
    owner, repo, ref: commitSha, path, view: 'content', ranges: [{ startLine: 1, endLine: 5 }],
  })));
  assert.deepEqual(plan({ files: [files[0]] }), []);
});

test('split by supplied limits without losing holes or expanding ranges line by line', () => {
  const want = [[7, 11], [2, 4], [5, 7], [17, 19], [30, Number.MAX_SAFE_INTEGER]];
  const verified = [[1, 2], [6, 8], [7, 9], [15, 18], [Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER]];
  const calls = plan({ files: [{ ...source, want, verified }], maxRanges: 2 });
  const queries = calls.flatMap(c => c.queries);
  assert.deepEqual(queries.map(q => q.ranges.length), [2, 2]);
  assert.deepEqual(queries.flatMap(q => q.ranges.map(r => [r.startLine, r.endLine])), [
    [3, 5], [10, 11], [19, 19], [30, Number.MAX_SAFE_INTEGER - 1],
  ]);
});

test('reject unpinned, malformed or ambiguous evidence before emitting any calls', () => {
  const valid = { ...source, want: [[1, 4]] };
  for (const limits of [{ maxQueries: 0 }, { maxRanges: -1 }, { maxQueries: 1.5 }]) {
    assert.throws(() => planReads({ files: [valid], ...limits }));
  }
  for (const bad of [{ commitSha: 'main' }, { want: [[2, 1]] }, { verified: [[0, 1]] }, { verified: [[1, 1.5]] }, { cursor: 'opaque' }]) {
    const child = spawnSync(process.execPath, [script], { input: JSON.stringify({ files: [valid, { ...valid, ...bad }] }) });
    assert.equal(child.status, 2);
    assert.equal(JSON.parse(child.stdout).ok, false);
  }
});

test('multi-row calls share the pin once without moving it across call boundaries', () => {
  const { owner, repo, commitSha: ref } = source;
  const row = { ...source, want: [[1, 1], [3, 3]] };
  const files = [row, { ...row, path: 'other.ts' }, { ...row, repo: 'fork' }];
  const [first, second] = planReads({ files, maxQueries: 2 });
  const { queries, ...scope } = first;
  assert.deepEqual(scope, { owner, repo, ref });
  for (const q of queries) {
    for (const key of Object.keys(scope)) assert.ok(!Object.hasOwn(q, key));
  }
  assert.deepEqual(second, planReads({ files: files.slice(2) })[0]);
  assert.deepEqual(queries.map(q => q.path), files.slice(0, 2).map(f => f.path));
  const [mixed] = planReads({ files: [row, { ...row, commitSha: 'b'.repeat(40) }] });
  assert.deepEqual(mixed.queries.map(q => q.ref), [ref, 'b'.repeat(40)]);
});
