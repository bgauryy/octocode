import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { collectionRoute, walk } from './walk.mjs';

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), 'walk.mjs');
const SCHEMA = { collectionPaths: ['/data/files', '/data/files/*/matches'] };
const FIRST = { queries: [{ matchString: ['x'] }] };

/** A CLI stand-in: replies keyed by the input each call sends; `calls` records what was sent. */
function server(replies) {
  const calls = [];
  const run = ([tool, input]) => {
    calls.push([tool, JSON.parse(input)]);
    const reply = replies[input];
    return reply === undefined ? { status: 2, stdout: JSON.stringify({ error: `no page for ${input}`, errorCode: 'invalidInput' }) } : { status: 0, stdout: JSON.stringify(reply) };
  };
  return { run, calls };
}
const next = cursor => ({ tool: 'localSearch', input: { cursor } });
const key = input => JSON.stringify(input);
const codes = result => result.violations.map(item => item.code);

test('collection paths match one step per *, and a reference reduces to its target', () => {
  const route = collectionRoute({ collectionPaths: ['/data/files', '/data/files/*/matches'], collectionRefs: [{ path: '/data/files/*/files', target: '/data/files' }] });
  assert.equal(route('/data/files'), true);
  assert.equal(route('/data/files/3/matches'), true);
  assert.equal(route('/data/files/3/files/1/matches'), true);
  // A folder group's entries are a collection; a file row's fields beside it are not.
  const folders = collectionRoute({ collectionPaths: ['/data/files', '/data/files/*/*~1', '/data/files/*/matches'] });
  assert.equal(folders('/data/files/0/src~1'), true);
  assert.equal(folders('/data/files/0/pagination'), false);
  assert.equal(folders('/data/files/0/matches'), true);
  assert.equal(route('/data/skippedPaths'), false);
});

test('a walk joins parts at their continued element and text, applies shared facts, and passes', () => {
  const { run, calls } = server({
    [key(FIRST)]: {
      shared: { data: { commitSha: 'abc' } },
      results: [{ index: 0, rowPart: { part: 1, of: 3 }, data: { pagination: { unit: 'lines', offset: 0, length: 3 }, files: [{ path: 'a', matches: [{ line: 1 }] }, { path: 'b', matches: [{ line: 1, value: 'lo' }] }] } }],
      next: next('c1'),
    },
    [key({ cursor: 'c1' })]: {
      results: [{ index: 0, rowPart: { part: 2, of: 3, text: '/data/files/1/matches/0/value' }, data: { commitSha: 'abc', pagination: { unit: 'lines', offset: 0, length: 3 }, files: [{ path: 'b', matches: [{ line: 1, value: 'ng' }] }] } }],
      next: next('c2'),
    },
    [key({ cursor: 'c2' })]: {
      results: [{ index: 0, rowPart: { part: 3, of: 3, continues: { array: '/data/files', index: 1 } }, data: { commitSha: 'abc', pagination: { unit: 'lines', offset: 0, length: 3 }, files: [{ path: 'b', matches: [{ line: 2 }] }, { path: 'c', matches: [{ line: 9 }] }] } }],
    },
  });
  const result = walk({ tool: 'localSearch', input: FIRST, run, schema: SCHEMA });
  assert.deepEqual(result.violations, []);
  assert.equal(result.ok, true);
  assert.equal(result.pages, 3);
  assert.deepEqual(calls.map(([, input]) => input), [FIRST, { cursor: 'c1' }, { cursor: 'c2' }], 'each next.input is sent unchanged');
  assert.deepEqual(result.rows, [{ index: 0, slices: 1, parts: 3, collections: { '/data/files': 3, '/data/files/*/matches': 4 } }]);
  assert.deepEqual(result.results[0].data.files, [
    { path: 'a', matches: [{ line: 1 }] },
    { path: 'b', matches: [{ line: 1, value: 'long' }, { line: 2 }] },
    { path: 'c', matches: [{ line: 9 }] },
  ]);
  assert.equal(result.results[0].data.commitSha, 'abc');
});

test('a later row page is its own slice, and its text window must start where the last ended', () => {
  const page = (offset, length, total, nextCursor) => ({ results: [{ index: 0, data: { pagination: { unit: 'lines', offset, length, ...(total && { total }) }, files: [{ path: `f${offset}`, matches: [{ line: offset }] }] } }], ...(nextCursor && { next: next(nextCursor) }) });
  const tiled = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: page(0, 5, 0, 'p2'), [key({ cursor: 'p2' })]: page(5, 2, 7) }).run });
  assert.deepEqual(codes(tiled), []);
  assert.equal(tiled.rows[0].slices, 2);

  const gap = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: page(0, 5, 0, 'p2'), [key({ cursor: 'p2' })]: page(6, 2, 8) }).run });
  assert.deepEqual(codes(gap), ['paginationGap']);
  const overlap = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: page(0, 5, 0, 'p2'), [key({ cursor: 'p2' })]: page(4, 3, 7) }).run });
  assert.deepEqual(codes(overlap), ['paginationOverlap']);
  const short = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: page(0, 5, 9) }).run });
  assert.deepEqual(codes(short), ['paginationShort']);
});

test('a repeated cursor, an out-of-order part and an unfinished row are violations', () => {
  const part = (n, of) => ({ index: 0, rowPart: { part: n, of }, data: { files: [{ path: `p${n}`, matches: [] }] } });
  const loop = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { results: [part(1, 3)], next: next('a') }, [key({ cursor: 'a' })]: { results: [part(2, 3)], next: next('a') } }).run });
  assert.deepEqual(codes(loop), ['repeatedCursor', 'unfinishedRow']);

  const skipped = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { results: [part(1, 3)], next: next('a') }, [key({ cursor: 'a' })]: { results: [part(3, 3)] } }).run });
  assert.deepEqual(codes(skipped), ['partOrder']);
});

test('a walk opened at a cursor inside a row joins later parts by the coordinates of the whole row', () => {
  const START = { cursor: 'p2' };
  const part = (n, marker, files) => ({ results: [{ index: 0, rowPart: { part: n, of: 4, ...marker }, data: { files } }] });
  const opened = (array, index) => walk({
    tool: 'localSearch', input: START, schema: SCHEMA, run: server({
      [key(START)]: { ...part(2, { continues: { array: '/data/files/2/matches', index: 4 } }, [{ path: 'c', matches: [{ line: 5 }] }, { path: 'd', matches: [{ line: 1, value: 'lo' }] }]), next: next('p3') },
      [key({ cursor: 'p3' })]: { ...part(3, { text: '/data/files/3/matches/0/value' }, [{ path: 'd', matches: [{ line: 1, value: 'ng' }, { line: 2 }] }]), next: next('p4') },
      [key({ cursor: 'p4' })]: part(4, { continues: { array, index } }, [{ path: 'd', matches: [{ line: 2 }, { line: 3 }] }, { path: 'e', matches: [{ line: 9 }] }]),
    }).run,
  });
  const result = opened('/data/files/3/matches', 1);
  assert.deepEqual(result.violations, []);
  assert.deepEqual(result.rows, [{ index: 0, slices: 1, parts: 3, openedAt: { part: 2, of: 4 }, collections: { '/data/files': 3, '/data/files/*/matches': 5 } }]);
  assert.deepEqual(result.results[0].data.files, [
    { path: 'c', matches: [{ line: 5 }] },
    { path: 'd', matches: [{ line: 1, value: 'long' }, { line: 2 }, { line: 3 }] },
    { path: 'e', matches: [{ line: 9 }] },
  ]);

  // An element the opened walk never held, before it or after it, is still named as missing.
  for (const [array, index] of [['/data/files/1/matches', 1], ['/data/files/3/matches', 2], ['/data/files/4/matches', 0]]) {
    assert.deepEqual(codes(opened(array, index)), ['badContinuation'], `${array}/${index}`);
  }
  // A walk from its request starts every row at part 1.
  const request = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: part(4, {}, []) }).run });
  assert.deepEqual(codes(request), ['partOrder']);
});

test('the same page twice, repeated evidence and a changed repeated field are violations', () => {
  const same = { results: [{ index: 0, data: { files: [] } }] };
  const twice = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { ...same, next: next('a') }, [key({ cursor: 'a' })]: same }).run });
  assert.deepEqual(codes(twice), ['repeatedPage']);

  const repeated = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { results: [{ index: 0, data: { files: [{ path: 'a', matches: [{ line: 1 }, { line: 1 }] }] } }] } }).run });
  assert.deepEqual(codes(repeated), ['repeatedEvidence']);

  const changed = walk({
    tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({
      [key(FIRST)]: { results: [{ index: 0, rowPart: { part: 1, of: 2 }, data: { filesScanned: 3, files: [] } }], next: next('a') },
      [key({ cursor: 'a' })]: { results: [{ index: 0, rowPart: { part: 2, of: 2 }, data: { filesScanned: 4, files: [] } }] },
    }).run,
  });
  assert.deepEqual(codes(changed), ['contextDisagrees']);
});

test('a later part states required evidence its first part delivered as an empty string: the first value holds', () => {
  const part = (n, label, value) => ({ index: 0, rowPart: { part: n, of: 2, ...(n > 1 ? { text: '/data/files/0/matches/0/value' } : {}) }, data: { meta: { label }, files: [{ path: 'a', matches: [{ line: 1, value }] }] } });
  const pages = (later) => server({ [key(FIRST)]: { results: [part(1, 'first', 'lo')], next: next('a') }, [key({ cursor: 'a' })]: { results: [part(2, later, 'ng')] } }).run;
  assert.deepEqual(codes(walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: pages('') })), []);
  assert.deepEqual(codes(walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: pages('second') })), ['contextDisagrees']);
});

test('every query index needs a row; partial and failed rows are disclosed, not violations', () => {
  const two = { queries: [{ matchString: ['x'] }, { matchString: ['y'] }] };
  const missing = walk({ tool: 'localSearch', input: two, schema: SCHEMA, run: server({ [key(two)]: { results: [{ index: 0, data: { isPartial: true, partialReasons: ['scanBudget'], files: [] } }] } }).run });
  assert.deepEqual(codes(missing), ['missingIndex']);
  assert.deepEqual(missing.partial, [{ index: 0, slice: 0, isPartial: true, partialReasons: ['scanBudget'], terminalLimit: undefined }]);

  const failed = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { results: [{ index: 0, data: { errorCode: 'pathNotFound', error: 'no such path' } }] } }).run });
  assert.equal(failed.ok, true);
  assert.deepEqual(failed.rowErrors, [{ index: 0, slice: 0, errorCode: 'pathNotFound', error: 'no such path' }]);
});

test('a command of several paths answers one row per path, each expected', () => {
  const warnings = ['read a command of 3 paths as one query per path, queries[0] to queries[2]'];
  const walked = rows => walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run: server({ [key(FIRST)]: { results: rows.map(index => ({ index, data: { files: [{ path: `f${index}` }] } })), warnings } }).run });
  assert.deepEqual(codes(walked([0, 1, 2])), []);
  assert.deepEqual(codes(walked([0, 1])), ['missingIndex']);
  assert.deepEqual(codes(walked([0, 1, 2, 3])), ['unexpectedIndex']);
});

test('a row our own output contract withheld fails the walk, named apart from one the provider or the caller failed', () => {
  const ISSUE = { queries: [{ operation: 'issue', owner: 'expressjs', repo: 'express', number: 5987, sections: ['comments'] }] };
  const second = data => walk({
    tool: 'ghGetHistoryItem', input: ISSUE, schema: { collectionPaths: ['/data/issues', '/data/issues/*/comments'] }, run: server({
      [key(ISSUE)]: { results: [{ index: 0, data: { issues: [{ number: 5987, comments: [{ id: 1 }] }] } }], next: { tool: 'ghGetHistoryItem', input: { cursor: 'c2' } } },
      [key({ cursor: 'c2' })]: { results: [{ index: 0, data }] },
    }).run,
  });
  // Page 2 as build 20.4.0+1979fe7a answered it (recorded): 17 of the issue's 22 comments were lost behind this row.
  const withheld = second({
    error: 'Row output violated the ghGetHistoryItem contract and was withheld: data.commitSha: Missing required field: commitSha; or send pullRequests or baseCommitSha and headCommitSha and aheadBy and behindBy or runId or error instead',
    errorCode: 'outputContractViolation',
    hints: ['Report the errorCode and failing call as a tool failure. Follow applicable recovery calls; do not infer absence or retry unchanged repeatedly.'],
  });
  assert.equal(withheld.ok, false);
  assert.deepEqual(withheld.violations.map(({ code, page, index }) => ({ code, page, index })), [{ code: 'outputContractViolation', page: 2, index: 0 }]);
  assert.match(withheld.violations[0].message, /was withheld: data\.commitSha/);
  assert.deepEqual(withheld.rowErrors, [], 'a withheld row is a violation, not an isolated row error');

  for (const errorCode of ['notFound', 'forbidden', 'rateLimited', 'invalidInput']) {
    const failed = second({ errorCode, error: 'the provider or the caller' });
    assert.deepEqual(codes(failed), ['rowLost'], errorCode);
    assert.deepEqual(failed.rowErrors.map(row => row.errorCode), [errorCode]);
  }
});

test('a row that answered and then fails on a later page fails the walk: its remaining evidence never came', () => {
  const second = (input, results) => walk({
    tool: 'localSearch', input, schema: SCHEMA, run: server({
      [key(input)]: { results: [{ index: 0, data: { files: [{ path: 'a.rs' }] } }], next: next('c2') },
      [key({ cursor: 'c2' })]: { results },
    }).run,
  });
  for (const errorCode of ['requestTimeout', 'staleSnapshot', 'rateLimited']) {
    const cut = second(FIRST, [{ index: 0, data: { errorCode, error: 'it stopped' } }]);
    assert.equal(cut.ok, false, errorCode);
    assert.deepEqual(cut.violations.map(({ code, page, index }) => ({ code, page, index })), [{ code: 'rowLost', page: 2, index: 0 }]);
  }
  // A query whose first answer is an error, on whatever page, lost nothing: that is its own answer.
  const own = second({ queries: [{ matchString: ['x'] }, { matchString: ['y'] }] }, [{ index: 1, data: { errorCode: 'pathNotFound', error: 'no such path' } }]);
  assert.equal(own.ok, true);
  assert.deepEqual(own.rowErrors.map(row => row.index), [1]);
});

test('--max-pages stops a walk that has not ended and names the pending call', () => {
  const { run } = server({ [key(FIRST)]: { results: [{ index: 0, data: { files: [] } }], next: next('a') } });
  const result = walk({ tool: 'localSearch', input: FIRST, schema: SCHEMA, run, maxPages: 1 });
  assert.deepEqual(codes(result), ['notTerminated']);
  assert.match(result.violations[0].message, /"cursor":"a"/);
});

test('the command exits 2 on a refused first call or bad arguments and 1 on a violation', { skip: process.platform === 'win32' }, t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-walk-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const bin = path.join(dir, 'octocode-mcp');
  // Refuses any request whose matchString is "bad"; otherwise loops on one cursor.
  fs.writeFileSync(bin, `#!/usr/bin/env node
const [tool, input] = process.argv.slice(2);
if (tool === 'schema') { console.log(JSON.stringify(${JSON.stringify(SCHEMA)})); process.exit(0); }
if (input.includes('"bad"')) { console.log(JSON.stringify({ error: 'unknown field', errorCode: 'invalidInput', errorClass: 'correctInput' })); process.exit(2); }
console.log(JSON.stringify({ results: [{ index: 0, data: { files: [{ path: input, matches: [] }] } }], next: { tool: 'localSearch', input: { cursor: 'same' } } }));
`, { mode: 0o755 });
  const call = (...args) => spawnSync(process.execPath, [SCRIPT, ...args], { encoding: 'utf8' });
  const refused = call('localSearch', '{"queries":[{"matchString":["bad"]}]}', '--bin', bin);
  assert.equal(refused.status, 2);
  assert.equal(JSON.parse(refused.stdout).error.code, 'invalidInput');
  assert.equal(call('localSearch', 'not json').status, 2);
  assert.equal(call('localSearch', '{}', '--max-pages', '0').status, 2);
  const looped = call('localSearch', '{"queries":[{"matchString":["x"]}]}', '--bin', bin);
  assert.equal(looped.status, 1);
  assert.deepEqual(JSON.parse(looped.stdout).violations.map(item => item.code), ['repeatedCursor']);
});

test('a display walk stops before sending malformed or cross-tool continuations', () => {
  for (const invalid of [
    {tool:'localFetch',input:{cursor:'elsewhere'}},
    {tool:'localSearch',input:{cursor:'',queries:[]}},
    {tool:'localSearch',input:{cursor:'c',queries:FIRST.queries}},
    {input:{cursor:'missing-tool'}},
  ]) {
    const {run,calls}=server({[key(FIRST)]:{results:[{index:0,data:{files:[]}}],next:invalid}});
    const result=walk({tool:'localSearch',input:FIRST,run,schema:SCHEMA});
    assert.deepEqual(codes(result),['badContinuation']);
    assert.equal(calls.length,1);
  }
});

test('an empty page with a fresh cursor cannot start a no-progress loop', () => {
  const {run,calls}=server({[key(FIRST)]:{results:[],next:next('unused')}});
  const result=walk({tool:'localSearch',input:FIRST,run,schema:SCHEMA});
  assert(codes(result).includes('noProgress'));
  assert.equal(calls.length,1);
});

test('a match window can omit bytes only with a disclosed full-line read for the same target', () => {
  const tool = 'localFetch';
  const input = { queries: [{ path: 'a.ts', matchString: ['hit'] }] };
  const range = { startLine: 2, endLine: 2 };
  const lead = { path: 'a.ts', ranges: [range], view: 'content' };
  const page = (offset, cursor, fields = {}) => ({
    results: [{ index: 0, data: { pagination: { unit: 'bytes', offset, length: 5, total: 100 }, ...fields } }],
    ...(cursor && { next: { tool, input: { cursor } } }),
  });
  const check = (read, request = input, resume = true) => {
    const related = [{ tool, input: { queries: [read] } }];
    const { run } = server({
      [key(request)]: page(0, 'window'),
      [key({ cursor: 'window' })]: page(50, resume && 'tail', { continuesLine: 2, warnings: ['match context'], related }),
      [key({ cursor: 'tail' })]: page(95),
    });
    return codes(walk({ tool, input: request, schema: SCHEMA, run }));
  };
  assert.deepEqual(check(lead), []);
  assert.deepEqual(check(lead, input, false), []);
  assert.deepEqual(check({ ...lead, path: 'b.ts' }), ['paginationGap', 'paginationGap']);
  assert.deepEqual(check({ ...lead, ranges: [{ startLine: 3, endLine: 3 }] }, input, false), ['paginationGap', 'paginationShort']);
  assert.deepEqual(check(lead, { queries: [{ path: lead.path }] }, false), ['paginationGap', 'paginationShort']);
});

test('a multi-page match starts after a gap, but cannot skip bytes inside its window', () => {
  const tool = 'ghGetFileContent';
  const input = { owner: 'owner', repo: 'repo', ref: 'rev', queries: [{ path: 'a.ts', matchString: ['hit'] }] };
  const check = (middle,ref='rev') => {
    const read = { owner:input.owner, repo:input.repo, ref, path:'a.ts', view:'content', ranges:[{startLine:2,endLine:2}] };
    const page = (offset, cursor, fields = {}) => ({
      results: [{index:0,data:{pagination:{unit:'bytes',offset,length:10,total:100}, ...fields}}],
      ...(cursor && {next:{tool,input:{cursor}}}),
    });
    const {run}=server({
      [key(input)]:page(0,'first'),
      [key({cursor:'first'})]:page(30,'end',{continuesLine:2}),
      [key({cursor:'end'})]:page(middle,null,{continuesLine:2,warnings:['matched'],related:[{tool,input:{queries:[read]}}]}),
    });
    return codes(walk({tool,input,schema:SCHEMA,run}));
  };
  assert.deepEqual(check(40), []);
  assert.deepEqual(check(42), ['paginationGap']);
  assert.deepEqual(check(40,'other'), ['paginationGap','paginationShort']);
});
