import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { evidence } from './e2e/mcp-evidence.mjs';
import { rebuiltScorecards } from './e2e/scorecard.mjs';
import {
  Run,
  compactJson,
  differences,
  normalized,
  querySchemaDifferences,
  selectorValues,
  sentSelectors,
  summarize,
} from './e2e/harness.mjs';
import {
  EXPECT,
  FILES,
  linesOf,
  unnumbered,
  writeFixtures,
} from './e2e/fixtures.mjs';
import { uncovered } from './e2e.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

test('wire checks distinguish JSON padding from source whitespace', () => {
  const source = JSON.stringify({ text: ' " \t  \\ λ \n "   ' });
  assert(compactJson(source));
  assert(compactJson('{"number":1.00}'));
  for (const text of ['{ "a":0}', '[1, 2]', '[1,\t2]', '{}\n', '']) {
    assert(!compactJson(text));
  }
});

test('compact record parity restores per-page tables without merging missing cells and null', () => {
  const table = { columns: ['url', 'type'], rows: [['one', null], ['two']] };
  const batch = references => ({
    results: [
      {
        index: 1,
        rowPart: { part: 2, of: 3 },
        data: { advisories: [{ references }] },
      },
    ],
    next: { tool: 'securityCheck', input: { cursor: 'opaque' } },
  });
  assert.deepEqual(
    evidence('securityCheck', batch(table)),
    batch([{ url: 'one', type: null }, { url: 'two' }])
  );
  assert.deepEqual(
    evidence(
      'securityCheck',
      batch({
        columns: ['url'],
        rows: [['one'], ['two']],
        shared: { type: 'WEB' },
      })
    ),
    batch([
      { url: 'one', type: 'WEB' },
      { url: 'two', type: 'WEB' },
    ])
  );
  for (const broken of [
    { ...table, shared: { url: 'override' } },
    { columns: ['url', 'url'], rows: [['one', 'two']] },
    { columns: ['url'], rows: [['one', 'two']] },
    { ...table, next: {} },
  ])
    assert.throws(() => evidence('securityCheck', batch(broken)));
  assert.deepEqual(
    evidence('ghSearchHistory', {
      results: [
        { index: 0, data: { issueTitles: ['7: x: y'] } },
        { index: 1, data: { prTitles: ['8: other'] } },
      ],
    }).results.map(row => row.data),
    [{ issues: ['7 - -: x: y'] }, { pullRequests: ['8 - -: other'] }]
  );
});

test('read parity restores each sparse window and keeps batch identity', () => {
  const hits = '2:first\n3:--\n7:  café\n';
  const content = '2:first\n3:--\n--\n7:  café\n';
  const scopes = '2-7: example';
  const shared = { data: { commitSha: 'a'.repeat(40) } };
  const neighbor = { index: 1, data: { content: '1:exact' } };
  const batch = data => ({ shared, results: [{ index: 0, data }, neighbor] });
  assert.deepEqual(
    evidence('ghGetFileContent', batch({ hits, scopes })),
    batch({ content: `[hits]\n${scopes}\n--\n${content}` })
  );
  assert.deepEqual(evidence('localFetch', batch({ hits })), batch({ content }));
  assert.throws(() => evidence('localFetch', batch({ hits, content })));
  assert.throws(() => evidence('ghGetFileContent', batch({ scopes })));
  assert.throws(() => evidence('localFetch', batch({ hits: '3:x\n2:y' })));
});

test('read parity restores gaps before context without changing markers or CRLF', () => {
  const hits = '1-before\r\n2:match\n3-after\n8-before\n9:match\n10-after';
  const content = hits.replace('\n8-', '\n--\n8-');
  const scopes = '2-9:λ';
  const lead = '[hits]\n' + scopes + '\n--\n';
  for (const tool of ['ghGetFileContent', 'localFetch']) {
    const data =
      tool === 'localFetch' ? { hits: lead + hits } : { hits, scopes };
    assert.deepEqual(evidence(tool, { data }), {
      results: [{ index: 0, data: { content: lead + content } }],
    });
    assert.throws(() => evidence(tool, { data: { hits: '1:a\n1-b' } }));
  }
});

test('pull request facts expand across indexed selections only when unambiguous', () => {
  const pullRequest = {
    number: 5,
    headCommitSha: 'c'.repeat(40),
    title: 'fix',
  };
  const results = [1, 0].map(index => ({
    index,
    data: { pullRequests: [{ files: [{ path: index + '.rs' }] }] },
  }));
  const lean = () => structuredClone({ shared: { pullRequest }, results });
  const full = structuredClone(results);
  for (const row of full) Object.assign(row.data.pullRequests[0], pullRequest);
  assert.deepEqual(evidence('ghGetHistoryItem', lean()), { results: full });
  const conflict = lean();
  conflict.results[1].data.pullRequests[0].number = 6;
  assert.throws(() => evidence('ghGetHistoryItem', conflict));
  const ambiguous = lean();
  ambiguous.results[0].data.pullRequests.push({});
  assert.throws(() => evidence('ghGetHistoryItem', ambiguous));
});

test('parity reconstructs complete recursive GitHub trees without hiding mismatches', () => {
  const ref = 'a'.repeat(40);
  const files = [
    'package.json (2)',
    'src/ (92)',
    { 'src/': ['a (β) (5)', 'sub/'] },
    'src/sub/b (7)',
  ];
  const restore = (data, envelope = {}, query = { ref }) =>
    evidence('ghStructure', { data, ...envelope }, { queries: [query] })
      .results[0].data;
  assert.deepEqual(restore({ files }), {
    files,
    commitSha: ref,
    summary: { fileCount: 3, dirCount: 2, bytes: 14 },
  });
  const other = 'b'.repeat(40);
  const summary = { fileCount: 1, dirCount: 2, bytes: 14 };
  assert.deepEqual(restore({ files, summary, commitSha: other }), {
    files,
    summary,
    commitSha: other,
  });
  assert.deepEqual(
    restore({ files }, { next: { input: { cursor: 'next' } } }),
    { files }
  );
  assert.equal(restore({ files }, {}, { ref: 'main' }).commitSha, undefined);
  assert.deepEqual(restore({ files, summary }), { files, summary });
  assert.throws(() => restore({ files: [] }));
  const query = { ref, path: 'src' };
  assert.throws(() =>
    restore({ path: 'src', files: ['src/deep/x (1)'] }, {}, query)
  );
  assert.throws(() => restore({ entries: ['x (1)'] }, {}, query));
  assert.throws(() =>
    restore({ path: 'src', entries: ['deep/x (1)'] }, {}, query)
  );
  assert.deepEqual(restore({ path: 'src', entries: ['beta (3)'] }, {}, query), {
    path: 'src',
    files: ['src/beta (3)'],
    commitSha: ref,
    summary: { fileCount: 1, dirCount: 0, bytes: 3 },
  });
  for (const bad of [
    'unsized',
    'src/a (5)',
    'link (link -> target)',
    { 'src/': ['a/b (5)'] },
    { 'src/': [], 'lib/': [] },
  ])
    assert.throws(() => restore({ files: [bad] }));
});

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
  run.record(
    't',
    { queries: [{ operation: 'a', view: 'content' }] },
    { results: [{ index: 0, data: { files: [] } }] }
  );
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
  const empty = spawnSync(process.execPath, [script, '--bin', ''], {
    encoding: 'utf8',
  });
  assert.equal(empty.status, 2);
  assert.match(empty.stderr, /--bin/);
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
                    'M +3 -2 parser tests.rs',
                  ],
                },
                { path: 'README.md' },
                'A +3 -0 docs/new.md',
                'M +1 -1 docs/new.md',
                'docs/review notes.md',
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
    'crates/mbe/src/parser tests.rs',
    'crates/mbe/src/parser.rs',
    'docs/new.md',
    'docs/new.md',
    'docs/review notes.md',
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

test('compact page forms preserve tied matches, literal titles and capture names', () => {
  const result = (tool, data) => evidence(tool, { data }).results[0].data;
  const groups = [
    { text: 'a: λ', lines: [1, 1, 4] },
    { text: 'b', lines: [1, 2] },
  ];
  for (const tool of ['localSearch', 'structureSearch', 'lspSearch']) {
    const data = result(tool, { files: [{ path: 'x', matchGroups: groups }] });
    assert.deepEqual(data.files[0].matches, [
      '1:a: λ',
      '1:a: λ',
      '1:b',
      '2:b',
      '4:a: λ',
    ]);
    assert.throws(() =>
      result(tool, { files: [{ path: 'x', matches: [], matchGroups: groups }] })
    );
  }
  const run = '3 2026-11-23T00:00:00Z actor success';
  const payload = () => ({
    event: 'pull_request',
    workflows: { 'build.yml': 'build' },
    workflowRuns: [
      run + ' ref=dev workflowName=build: title: workflowName=unchanged',
    ],
  });
  assert.deepEqual(result('ghSearchHistory', payload()).workflowRuns, [
    run +
      ' event=pull_request ref=dev workflow=build.yml: title: workflowName=unchanged',
  ]);
  const ambiguous = payload();
  ambiguous.workflows['two.yml'] = 'build';
  assert.throws(() => result('ghSearchHistory', ambiguous));
  const selection = {
    resources: { first: {}, shared: {} },
    captured: { first: {}, shared: {} },
    shared: { question: 'literal' },
  };
  const restored = result('clasify', { preview: { selection } }).preview
    .selection;
  assert.deepEqual(restored.captured, {
    first: { question: 'literal' },
    shared: { question: 'literal' },
  });
  assert(!Object.hasOwn(restored, 'shared'));
});
test('parity still checks user evidence whose name mentions timing or caching', () => {
  const fields = { cachedTokens: 10, durationSeconds: 3, cursorColor: 'red' };
  for (const key of Object.keys(fields)) {
    const changed = { ...fields, [key]: 'changed' };
    assert.notDeepEqual(normalized(changed), normalized(fields), key);
  }
  assert.notDeepEqual(
    normalized({ input: { cursor: 'token' } }),
    normalized({ input: {} })
  );
});

test('a failed query cannot cover a selector, and a tool with no case is visible', () => {
  const tool = 'localFetch';
  const run = new Run({});
  run.record(
    tool,
    { queries: [{ view: 'content' }] },
    { errorCode: 'invalidInput' }
  );
  const gaps = uncovered(
    run,
    [
      {
        name: tool,
        inputSchema: { properties: { view: { enum: ['content'] } } },
      },
      { name: 'newTool', inputSchema: {} },
    ],
    [[tool]],
    { all: true }
  );
  assert(gaps.some(g => g.tool === tool && g.value === 'content'));
  assert(gaps.some(g => g.tool === 'newTool'));
});

test('a mixed batch credits only its successful row by index', () => {
  const run = new Run({});
  run.record(
    't',
    { queries: [{ operation: 'good' }, { operation: 'bad' }] },
    {
      results: [
        { index: 1, status: 'error', data: { errorCode: 'invalidInput' } },
        { index: 0, data: { files: [] } },
      ],
    }
  );
  assert.deepEqual([...run.sent.get('t').operation], ['good']);
});

// Distinct opaque tokens force the harness to resume each transport on its
// own. Changing just the last page must turn an otherwise green run red.
async function pairedPages({
  diverge = false,
  repeat = false,
  stalled = false,
  exit = 0,
  isError = false,
} = {}) {
  const tool = 'localFetch';
  const calls = { mcp: [], cli: [] };
  const page = (side, input) => {
    calls[side].push(input.cursor);
    const n = calls[side].length;
    const line = diverge && side === 'cli' && n === 2 ? 'wrong' : 'line';
    const result = {
      results: [
        {
          index: 0,
          data: { path: 'a.txt', content: `${stalled ? 1 : n}:${line}\n` },
        },
      ],
    };
    if (n === 1 || (repeat && n === 2))
      result.next = { tool, input: { cursor: side } };
    if (stalled && n === 2)
      result.next = { tool, input: { cursor: side + '-another' } };
    return result;
  };
  const run = new Run({
    mcp: {
      request: async (_, { arguments: input }) => ({
        result: {
          isError,
          content: [{ text: JSON.stringify(page('mcp', input)) }],
        },
      }),
    },
  });
  run.cli = (_, input) => ({ status: exit, reply: page('cli', input) });
  await run.case(tool, 'pages', r =>
    r.pages(tool, { queries: [{ path: 'a.txt' }] })
  );
  return { calls, summary: summarize(run.cases), entry: run.cases[0] };
}

test('pagination compares every independent CLI and MCP page exactly once', async () => {
  const { calls, summary, entry } = await pairedPages();
  assert.deepEqual(calls, { mcp: [undefined, 'mcp'], cli: [undefined, 'cli'] });
  assert.equal(summary.failed, 0, JSON.stringify(entry.checks));
  assert(entry.calls.every(c => c.parity === true));
  const wrong = await pairedPages({ diverge: true });
  assert(wrong.summary.failed > 0);
  assert.notEqual(wrong.entry.calls[1].parity, true);
});

test('a repeated cursor fails before either client sends it again', async () => {
  const { calls, summary } = await pairedPages({ repeat: true });
  assert(summary.failed > 0);
  assert.equal(calls.mcp.length, 2);
});

test('a new cursor cannot hide repeated evidence', async () => {
  const { calls, summary } = await pairedPages({ stalled: true });
  assert(summary.failed > 0);
  assert.equal(calls.mcp.length, 2);
});

test('a case must check something or disclose why it could not run', async () => {
  const run = new Run({});
  await run.case('tool', 'empty', async () => {});
  assert(summarize(run.cases).failed > 0);
});

test('the full tier requires every operation and view even outside the default session', () => {
  const run = new Run({});
  const registered = [
    {
      name: 'optionalTool',
      inputSchema: {
        properties: {
          operation: { enum: ['get', 'list'] },
          view: { enum: ['details', 'summary'] },
        },
      },
    },
  ];
  const missing = () => uncovered(run, [], [], { all: true, registered });
  assert(missing().some(g => g.tool === 'optionalTool' && g.key === 'tool'));
  run.record(
    'optionalTool',
    { queries: [{ operation: 'list', view: 'details' }] },
    { results: [{ index: 0, data: {} }] }
  );
  assert.deepEqual(missing(), [
    { tool: 'optionalTool', key: 'operation', value: 'get' },
    { tool: 'optionalTool', key: 'view', value: 'summary' },
  ]);
});

test('identical evidence cannot mask a failed CLI process', async () => {
  const { summary, entry } = await pairedPages({ exit: 7 });
  assert(summary.failed > 0);
  assert.notEqual(entry.calls[0].parity, true);
});

test('resuming a batch changes only the cursor and credits late rows to the original queries', async () => {
  const tool = 'localFetch';
  const start = {
    queries: [
      { path: 'a', view: 'content' },
      { path: 'b', view: 'symbols' },
    ],
  };
  const page = (input, cursor) =>
    input.cursor
      ? { results: [{ index: 1, data: { content: '1:function b() {}' } }] }
      : {
          results: [{ index: 0, data: { content: '1:alpha' } }],
          next: { tool, input: { cursor } },
        };
  const run = new Run({
    mcp: {
      request: async (_, { arguments: input }) => ({
        result: { content: [{ text: JSON.stringify(page(input, 'mcp')) }] },
      }),
    },
  });
  const sent = [];
  run.cli = (_, input) => {
    sent.push(input);
    return { status: 0, reply: page(input, 'cli') };
  };
  await run.case(tool, 'resume', async client => {
    const first = await client.call(tool, start);
    await client.call(tool, { ...first.next.input, responseChars: 900 });
  });
  assert.deepEqual(sent.at(-1), { cursor: 'cli', responseChars: 900 });
  assert.deepEqual([...run.sent.get(tool).view], ['content', 'symbols']);
  assert.equal(summarize(run.cases).failed, 0);
});

test('identical evidence cannot mask an MCP error flag on successful rows', async () => {
  const { summary } = await pairedPages({ isError: true });
  assert(summary.failed > 0);
});

test('pagination counts the tool that replied, separating default calls from limits, cursors and errors', () => {
  const tool = 'localFetch';
  const next = { tool, input: { cursor: 'p2' } };
  const reply = { results: [{ index: 0, data: { content: 'ok' } }], next };
  const call = {
    tool,
    parity: true,
    input: { queries: [{}] },
    chars: 99,
    reply,
  };
  const summary = summarize([
    {
      tool: 'localSearch',
      unverified: [],
      checks: {},
      calls: [
        call,
        { ...call, input: { responseChars: 50 }, chars: 50 },
        { ...call, input: next.input, chars: 25 },
        { ...call, isError: true, chars: 250 },
        { ...call, parity: ['difference'] },
      ],
    },
  ]);
  assert.deepEqual(summary.pagination[tool], {
    defaultStarts: 1,
    defaultPaged: 1,
    explicitStarts: 1,
    cursorCalls: 1,
    maxDefaultStartChars: 99,
  });
});

test('input parity checks nested field types and shared scope, even when operations agree', () => {
  const owner = { type: 'string' };
  const properties = {
    owner,
    ranges: { type: 'array', items: { $ref: '#/$defs/range' } },
  };
  const $defs = {
    range: { type: 'object', properties: { startLine: { type: 'integer' } } },
  };
  const cli = { properties, required: ['owner', 'ranges'], $defs };
  const mcp = {
    properties: {
      owner,
      queries: { items: { properties, required: ['ranges'] } },
    },
    $defs,
  };
  assert.deepEqual(querySchemaDifferences(cli, mcp), []);
  for (const alter of [
    schema => delete schema.properties.owner,
    schema => (schema.properties.owner = { type: 'integer' }),
    schema => delete schema.properties.queries.items.properties.ranges,
    schema => (schema.$defs.range.properties.startLine.type = 'string'),
  ]) {
    const changed = structuredClone(mcp);
    alter(changed);
    assert(querySchemaDifferences(cli, changed).length > 0);
  }
});
