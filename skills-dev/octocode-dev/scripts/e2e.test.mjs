import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { rebuiltScorecards } from './e2e/scorecard.mjs';
import {
  Run,
  differences,
  normalized,
  selectorValues,
  sentSelectors,
  summarize,
} from './e2e/harness.mjs';
import {
  EXPECT,
  FILES,
  bytesOf,
  filesUnder,
  lineNumbers,
  linesOf,
  occurrences,
  unnumbered,
  writeFixtures,
} from './e2e/fixtures.mjs';
import { uncovered } from './e2e.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

test('parity ignores cursors, timings and cache fields and names the paths that differ', () => {
  const a = {
    results: [{ data: { content: 'x', elapsedMs: 3 } }],
    next: { input: { cursor: 'a' } },
    expiresAt: '1',
  };
  const b = {
    results: [{ data: { content: 'x', elapsedMs: 9 } }],
    next: { input: { cursor: 'b' } },
    expiresAt: '2',
  };
  assert.deepEqual(differences(normalized(a), normalized(b)), []);
  const c = { results: [{ data: { content: 'y' } }] };
  assert.deepEqual(differences(normalized(a).results, c.results), [
    '.0.data.content: "x" ≠ "y"',
  ]);
});

test('LSP parity checks diagnostics, saved-answer warnings and source', () => {
  const sourcePath = 'rs/src/main.rs';
  const live = {
    results: [
      {
        data: {
          files: [
            { path: sourcePath, matches: [`1:${linesOf(sourcePath)[0]}`] },
          ],
        },
      },
    ],
  };
  const pending = structuredClone(live);
  pending.results[0].data.lsp = {
    analysisContext: { diagnostics: 'unavailable' },
  };
  assert.match(
    differences(normalized(pending), normalized(live))[0],
    /^\.results\.0\.data\.lsp:/
  );
  const saved = structuredClone(live);
  saved.results[0].data.warnings = [
    'Answered from the definition saved for this unchanged workspace.',
  ];
  const stale = structuredClone(saved);
  stale.results[0].data.files[0].matches = ['1:fn helper() {}'];
  const compare = reply => differences(normalized(saved), normalized(reply));
  assert.deepEqual(compare(structuredClone(saved)), []);
  assert.match(compare(live)[0], /^\.results\.0\.data\.warnings:/);
  assert.match(compare(stale)[0], /^\.results\.0\.data\.files\.0\.matches\.0:/);
});

test('selector values are read from enums and consts at any depth, and only for operation and view', () => {
  const schema = {
    properties: {
      queries: {
        items: {
          anyOf: [
            {
              properties: {
                operation: { enum: ['a', 'b'] },
                view: { const: 'content' },
              },
            },
            {
              properties: { view: { enum: ['files'] }, other: { enum: ['x'] } },
            },
          ],
        },
      },
    },
  };
  assert.deepEqual(selectorValues(schema), {
    operation: ['a', 'b'],
    view: ['content', 'files'],
  });
  const sent = sentSelectors({
    queries: [{ operation: 'a', view: 'files' }, { view: 'content' }],
  });
  assert.deepEqual([...sent.operation], ['a']);
  assert.deepEqual([...sent.view].sort(), ['content', 'files']);
});

test('coverage names each listed value no call sent, only for the tools that ran', () => {
  const run = new Run({});
  run.record('t', { queries: [{ operation: 'a', view: 'content' }] });
  const listed = [
    {
      name: 't',
      inputSchema: {
        properties: {
          operation: { enum: ['a', 'b'] },
          view: { enum: ['content'] },
        },
      },
    },
    { name: 'u', inputSchema: { properties: { operation: { enum: ['z'] } } } },
  ];
  assert.deepEqual(uncovered(run, listed, [['t', 'case', () => {}]]), [
    { tool: 't', key: 'operation', value: 'b' },
  ]);
});

test('a case that throws fails with its message; checks and unverified items are counted per tool', async () => {
  const run = new Run({});
  await run.case('t', 'one', async r => {
    r.check('passes', true);
    r.check('fails', false, { why: 'x' });
  });
  await run.case('t', 'two', async () => {
    throw new Error('boom');
  });
  await run.case('u', 'three', async r =>
    r.unverified('server', 'not installed')
  );
  const summary = summarize(run.cases);
  assert.equal(summary.failed, 2);
  assert.equal(summary.unverified, 1);
  assert.match(run.cases[1].checks['case ran to its end'].evidence, /boom/);
});

test('the fixture expectations hold on the fixture text', () => {
  const calls = linesOf('local/src/calls.ts');
  for (const line of EXPECT.freeRunTaskLines)
    assert.match(calls[line - 1], /^\s*runTask\(/);
  assert.match(calls[EXPECT.receiverRunTaskLine - 1], /client\.runTask\(/);
  const long = linesOf('local/src/long.ts');
  assert.match(
    long[EXPECT.longUnicode.start - 1],
    /^export function longUnicode/
  );
  assert.equal(long[EXPECT.longUnicode.end - 1], '}');
  assert.match(long[EXPECT.longUnicode.end], /^export function afterLong/);
  assert.match(
    linesOf('local/src/receiver.rs')[EXPECT.receiverSendLine - 1],
    /client\.send\(/
  );
  assert.equal(lineNumbers('local/data/hits.txt', /\bbeacon\b/).length, 30);
  assert.equal(occurrences('local/data/hits.txt', /\bbeacon\b/g), 60);
  assert.equal(occurrences('local/data/hits.txt', /\bbeaconless\b/g), 30);
  assert.ok(
    bytesOf('local/tree/peer/c.txt') > bytesOf('local/tree/parent/b.txt')
  );
  assert.deepEqual(filesUnder('local/tree'), [
    'local/tree/parent/b.txt',
    'local/tree/parent/child/a.txt',
    'local/tree/peer/c.txt',
  ]);
  for (const [from, to] of EXPECT.semImports)
    assert.match(
      FILES[`sem/${from}`],
      new RegExp(`from "\\./${to.replace('.', '\\.')}"`)
    );
  const main = linesOf('rs/src/main.rs');
  assert.match(main[EXPECT.rustHelper.definition - 1], /^fn helper/);
  for (const line of EXPECT.rustHelper.references)
    assert.match(main[line - 1], /helper/);
});

test('numbered read rows rebuild the text they number', () => {
  assert.equal(unnumbered('1:a\n2:\tb\n3-'), 'a\n\tb\n');
  assert.equal(unnumbered('1:alpha\n'), 'alpha');
  // A text that itself opens with a mark stays whole; the tab gutter of earlier builds reads alike.
  assert.equal(unnumbered('1::a\n2--b\n3\t-c'), ':a\n-b\n-c');
});

test('fixtures are written where the cases read them', () => {
  const dir = fs.mkdtempSync(
    path.join(process.env.TMPDIR ?? os.tmpdir(), 'e2e-fixtures-')
  );
  try {
    writeFixtures(dir);
    for (const [file, text] of Object.entries(FILES))
      assert.equal(fs.readFileSync(path.join(dir, file), 'utf8'), text);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('the command explains itself and refuses a bad tier or a missing binary', () => {
  const script = path.join(HERE, 'e2e.mjs');
  const help = spawnSync(process.execPath, [script, '--help'], {
    encoding: 'utf8',
  });
  assert.equal(help.status, 0);
  assert.match(help.stdout, /--tier local/);
  const tier = spawnSync(process.execPath, [script, '--tier', 'nope'], {
    encoding: 'utf8',
  });
  assert.equal(tier.status, 2);
  const bin = spawnSync(
    process.execPath,
    [script, '--bin', path.join(HERE, 'no-such-binary')],
    { encoding: 'utf8' }
  );
  assert.equal(bin.status, 2);
  assert.match(bin.stderr, /does not exist/);
});

test('changed files are read from every history row shape', async () => {
  const { changedPaths } = await import('./e2e/github.mjs');
  const reply = {
    results: [
      {
        data: {
          pullRequests: [
            {
              files: [
                {
                  'crates/mbe/src/': [
                    'M +4 -0 benchmark.rs',
                    'M +15 -4 parser.rs',
                  ],
                },
                { path: 'README.md' },
                'A +3 -0 docs/new.md',
              ],
            },
          ],
        },
      },
    ],
  };
  assert.deepEqual([...changedPaths(reply)].sort(), [
    'README.md',
    'crates/mbe/src/benchmark.rs',
    'crates/mbe/src/parser.rs',
    'docs/new.md',
  ]);
});

test('Core checks raw graph replies before transport normalization', async () => {
  const run = new Run({});
  await run.case('graph', 'wire', async () => {
    for (const files of [1, '1']) {
      run.checkOutput('graphQuery', {
        results: [
          {
            index: 0,
            data: {
              graph: { id: 'snapshot' },
              operation: 'stats',
              languages: [{ language: 'js', files }],
            },
          },
        ],
      });
    }
  });
  assert.deepEqual(
    Object.values(run.cases[0].checks).map(check => check.ok),
    [true, false]
  );
});

test('a batch row rebuilds its Scorecard from the facts stated once for its scoredAt', () => {
  const stated = { score: 7.5, scoredAt: 'd', checks: { 'Code-Review': 7 } };
  const own = { scoredAt: 'd', checks: { 'Code-Review': 3 } };
  const rebuilt = rebuiltScorecards([
    { scorecard: stated },
    { scorecard: { scoredAt: 'd' } },
    { advisoryCount: 0 },
    { scorecard: own },
    { scorecard: { scoredAt: 'other' } },
  ]);
  assert.deepEqual(rebuilt[1], stated, 'an omitted fact is the last stated');
  assert.equal(rebuilt[2], undefined, 'a row without a Scorecard takes none');
  assert.deepEqual(rebuilt[3], { ...own, score: 7.5 }, 'its own facts win');
  assert.deepEqual(
    rebuilt[4],
    { scoredAt: 'other' },
    'another scoredAt shares nothing'
  );
});

test('release verification peels only the exact upstream tag', async () => {
  const { tagCommit } = await import('./e2e/releases.mjs');
  const ref = 'refs/tags/v1.0.0';
  const commit = '1'.repeat(40);
  const object = '2'.repeat(40);
  const neighbor = `${object}\t${ref}-rc1^{}\n`;
  assert.equal(tagCommit(`${commit}\t${ref}\n${neighbor}`, ref), commit);
  assert.equal(
    tagCommit(`${object}\t${ref}\n${commit}\t${ref}^{}\n${neighbor}`, ref),
    commit
  );
  assert.throws(() => tagCommit(neighbor, ref), /Missing Git ref/);
  assert.throws(() => tagCommit(`invalid\t${ref}`, ref), /Missing Git ref/);
});
