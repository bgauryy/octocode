import assert from 'node:assert/strict';
import path from 'node:path';
import test from 'node:test';
import { ENVELOPE_KEYS, evidenceOf, missingFrom, readHitsEvidence, rowsOf } from './evidence.mjs';
import { runPath } from './lib.mjs';
import { HOME, compareCall, extractCalls, observe } from './replay.mjs';
import { roundIn, scratch, storeRun } from './testing.mjs';

const SCHEMA = { collectionPaths: ['/data/files', '/data/files/*/matches'], collectionRefs: [] };
const lines = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => `${from + i}\tline ${from + i}`).join('\n');

/** A stand-in CLI: `pages` are the replies of one walk, linked by cursors. */
function fakeRun(pages) {
  return ([, json]) => {
    const input = JSON.parse(json);
    const at = input.cursor === undefined ? 0 : Number(input.cursor);
    const reply = { ...pages[at], ...(at + 1 < pages.length ? { next: { tool: 'localFetch', input: { cursor: String(at + 1) } } } : {}) };
    return { status: 0, stdout: JSON.stringify(reply), stderr: '' };
  };
}
const page = (content, offset, extra = {}) => ({ results: [{ index: 0, data: { content, totalLines: 6, pagination: { unit: 'lines', offset, length: content.split('\n').length }, ...extra } }] });
const INPUT = { queries: [{ path: 'src/a.rs' }] };
const observed = pages => observe({ tool: 'localFetch', input: INPUT, run: fakeRun(pages), schema: SCHEMA });
const compare = (base, cand, declared) => compareCall({ tool: 'localFetch', declared, observeOn: side => observed(side === 'base' ? base : cand) });

test('evidence is the lines, hits and values of the rows, not their envelope', () => {
  const rows = [{ index: 0, next: { read: 'x' }, data: { commitSha: 'abc', content: '1\ta\n2\tb\nunnumbered', hints: ['try'], pagination: { offset: 0 }, files: [{ path: 'f.ts', matches: [{ line: 3, value: 'x()', role: 'call' }], patch: '+a\n+a' }] } }];
  const items = [...evidenceOf(rows, { queries: [{ path: 'q.ts' }] }).keys()];
  assert.ok(items.includes('q0 line q.ts:1\ta') && items.includes('q0 line q.ts:2\tb'));
  assert.ok(items.includes('q0 match f.ts:3'));
  assert.ok(items.includes('q0 field /commitSha = "abc"'));
  assert.equal(items.filter(item => item.startsWith('q0 patch f.ts +a#')).length, 2, 'a repeated patch line counts each time');
  assert.ok(items.some(item => item.includes('unnumbered')));
  for (const key of ENVELOPE_KEYS) assert.ok(!items.some(item => item.includes(`/${key}`)), key);
  assert.equal(evidenceOf([{ index: 0, data: { errorCode: 'notFound', error: 'no' } }]).size, 0);
});

test('a hit in string form holds the evidence of the same hit in object form, and may gain text but not lose it', () => {
  const objects = evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: [{ line: 149, value: 'function getRouteRegex(' }] }] } }]);
  const strings = evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: ['149\tfunction getRouteRegex('] }] } }]);
  const longer = evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: ['149\tfunction getRouteRegex( (end 172)'] }] } }]);
  const shorter = evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: ['149\tfunction'] }] } }]);
  assert.deepEqual(missingFrom(objects, strings), []);
  assert.deepEqual(missingFrom(strings, objects), []);
  assert.deepEqual(missingFrom(objects, longer), []);
  assert.equal(missingFrom(objects, shorter).length, 1);
  const stated = evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: [{ line: 149, value: 'f(', role: 'call' }] }] } }]);
  assert.equal(missingFrom(stated, evidenceOf([{ index: 0, data: { files: [{ path: 'a.ts', matches: ['149\tf('] }] } }])).length, 1, 'what a hit states beside its text is evidence');
});

test('the tab gutter and the grep marks state the same evidence, in either direction', () => {
  const tab = [
    { index: 0, data: { content: '[outline]\n3-9\tfn a() {\n4\tlet x;\n--\n7\tb\n8\tc();\n9\t}', matchedLines: [8] } },
    { index: 1, data: { files: [{ path: 'g.ts', matches: ['10\tctx', '11\thit', '12\tctx'], matchedLines: [11], declarations: ['11\tfunction f (end 20)'] }] } },
    { index: 2, data: { files: [{ path: 'l.ts', matches: ['11\t10\tctx\n11\thit (in 0)'] }], value: '5\tx\n6\ty' } },
  ];
  const marked = [
    { index: 0, data: { content: '[outline]\n3-9:fn a() {\n4:let x;\n--\n7-b\n8:c();\n9-}' } },
    { index: 1, data: { files: [{ path: 'g.ts', matches: ['10-ctx', '11:hit', '12-ctx'], declarations: ['11:function f (end 20)'] }] } },
    { index: 2, data: { files: [{ path: 'l.ts', matches: ['11:10-ctx\n11:hit (in 0)'] }], value: '5:x\n6:y' } },
  ];
  const queries = [{ path: 'a.rs' }];
  const before = evidenceOf(tab, { queries });
  const after = evidenceOf(marked, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  assert.ok(before.has('q0 line a.rs:3-9\tfn a() {') && before.has('q0 hit a.rs:8') && before.has('q1 hit g.ts:11'));
  assert.ok(!after.has('q0 hit a.rs:7') && !after.has('q1 hit g.ts:10'), 'a context row is no hit');
  // A hit the candidate states as context is lost, and a line whose text starts like a mark keeps its text.
  const moved = [{ index: 0, data: { content: '[outline]\n3-9:fn a() {\n4:let x;\n--\n7:b\n8-c();\n9-}' } }, ...marked.slice(1)];
  assert.deepEqual(missingFrom(after, evidenceOf(moved, { queries })), ['q0 hit a.rs:8']);
  assert.ok(evidenceOf([{ index: 0, data: { content: '1:-x\n2::y' } }], { queries }).has('q0 line a.rs:1\t-x'));
  // A read of selected lines marks every row `:` and states no hits.
  assert.ok(![...evidenceOf([{ index: 0, data: { content: '1:a\n2:b' } }], { queries }).keys()].some(item => item.includes(' hit ')));
});

test('the gutter build and the one-grammar build state the same evidence, in either direction', () => {
  const queries = [{ path: 'a.rs', matchString: ['x'] }, { path: 'src' }, { path: 'src' }, { path: 'r.rs', ranges: [{ startLine: 8, endLine: 9 }], block: true }];
  const gutter = [
    { index: 0, data: { content: '[hits]\n12-40 run: 15, 22\n50, 51\n--\n14-a\n15:x\n16-b' } },
    { index: 1, data: { files: [{ path: 's.ts', declarations: ['11:function f (end 20)', '5:function g (end 5)', '15:function d (end 67, doc 8, exported)'], matches: ['118:117-ctx\n118:hit\n119-ctx (declares 0)', '28:27-a\n28:foo\n29-b\n30:baz (in 0|1, lines 28|30)', '7:plain (in 2)'] }] } },
    { index: 2, data: { files: [{ path: 't.rs', symbols: ['32:trait X (end 48)', '50:  fn y (end 50)'] }] } },
    { index: 3, data: { content: '7:def f():\n8:  a\n9:  b\n10:  return' } },
  ];
  const grammar = [
    { index: 0, data: { content: '[hits]\n12-40:run (hits 15, 22)\n50:(hits 50, 51)\n--\n14-a\n15:x\n16-b' } },
    { index: 1, data: { files: [{ path: 's.ts', declarations: ['11-20:function f', '5:function g', '15-67:function d (doc 8, exported)'], matches: ['117-ctx\n118:hit (declares 0)\n119-ctx', '27-a\n28:foo (in 0|1)\n29-b\n30:baz', '7:plain (in 2)'] }] } },
    { index: 2, data: { files: [{ path: 't.rs', symbols: ['32-48:trait X', '50:  fn y'] }] } },
    { index: 3, data: { content: '7-def f():\n8:  a\n9:  b\n10-  return' } },
  ];
  const before = evidenceOf(gutter, { queries });
  const after = evidenceOf(grammar, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  // The one grammar may only add: a ranges + block read now states its range's lines as hits.
  assert.deepEqual(missingFrom(after, before).filter(item => !item.startsWith('q3 hit ')), []);
  assert.ok(after.has('q3 hit r.rs:8') && !after.has('q3 hit r.rs:7'), 'block-added lines are context');
  assert.ok(after.has('q0 lead a.rs:22') && after.has('q0 lead a.rs:50'), 'each [hits] lead hit is its own item');
  assert.ok(after.has('q1 hit s.ts:118') && after.has('q1 hit s.ts:28') && !after.has('q1 hit s.ts:117'));
  // A window that loses its hit row's tag loses evidence.
  const untagged = structuredClone(grammar);
  untagged[1].data.files[0].matches[0] = '117-ctx\n118:hit\n119-ctx';
  assert.equal(missingFrom(before, evidenceOf(untagged, { queries })).length, 1);
});

test('a listing names each entry by its full path, whether a group dir is named from the row path or from the workspace', () => {
  const queries = [{ path: 'pkg', operation: 'tree' }, { path: '.', operation: 'files' }];
  const fromRow = [
    { index: 0, data: { path: 'pkg', files: ['README.md', { dir: 'src', files: ['a.ts (5)', { name: 'b.ts', bytes: 9 }] }], skippedPaths: { entries: [{ cause: 'ignored', count: 2, path: '.' }, { cause: 'ignored', count: 1, path: 'dist' }] } } },
    { index: 1, data: { path: '.', files: [{ dir: 'core', files: ['lib.rs'] }] } },
  ];
  const fromWorkspace = [
    { index: 0, data: { path: 'pkg', files: [{ dir: 'pkg', files: ['README.md'] }, { dir: 'pkg/src', files: ['a.ts (5)', { name: 'b.ts', bytes: 9 }] }], skippedPaths: { entries: [{ cause: 'ignored', count: 2, path: 'pkg' }, { cause: 'ignored', count: 1, path: 'pkg/dist' }] } } },
    { index: 1, data: { path: '.', files: [{ dir: 'core', files: ['lib.rs'] }] } },
  ];
  const before = evidenceOf(fromRow, { queries });
  const after = evidenceOf(fromWorkspace, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  // Each entry is named below what the request listed.
  assert.ok(before.has('q0 entry src/a.ts') && before.has('q0 entry README.md') && before.has('q1 entry core/lib.rs'));
  // An entry that moves to another folder is lost.
  const moved = structuredClone(fromWorkspace);
  moved[0].data.files[1].dir = 'pkg/lib';
  assert.ok(missingFrom(before, evidenceOf(moved, { queries })).includes('q0 entry src/a.ts'));
  // The folder-group build: no row path, each folder once as its key (entry path = folder + name), a lone entry and
  // the shared time stated whole, a line count labeled; the request may name the listed folder absolutely.
  const absolute = [{ path: '/work/clones/pkg', operation: 'tree' }, { path: '.', operation: 'files' }];
  const withTimes = structuredClone(fromWorkspace);
  withTimes[0].data.files[1].files[0] = 'a.ts (5, 12, 2026-12-02T18:28:31Z)';
  const folders = [
    { index: 0, data: { modifiedAt: '2026-12-02T18:28:31Z', files: ['pkg/README.md', { 'pkg/src/': ['a.ts (5, 12 lines)', { name: 'b.ts', bytes: 9 }] }], skippedPaths: { entries: [{ cause: 'ignored', count: 2, path: 'pkg' }, { cause: 'ignored', count: 1, path: 'pkg/dist' }] } } },
    { index: 1, data: { files: ['core/lib.rs'] } },
  ];
  const timed = evidenceOf(withTimes, { queries: absolute });
  const grouped = evidenceOf(folders, { queries: absolute });
  assert.deepEqual(missingFrom(timed, grouped), []);
  assert.deepEqual(missingFrom(grouped, timed), []);
  const refiled = structuredClone(folders);
  refiled[0].data.files[1] = { 'pkg/lib/': refiled[0].data.files[1]['pkg/src/'] };
  assert.ok(missingFrom(timed, evidenceOf(refiled, { queries: absolute })).includes('q0 entry src/a.ts'));
});

test('what a page cut decides (declaration indexes, scan progress, a split file\'s pieces, a read\'s next key) is no evidence', () => {
  const queries = [{ path: 'src', matchString: ['x'] }];
  // One file's hits cut 2 + 1 with page-local declaration indexes, against 1 + 2.
  const early = [
    { index: 0, data: { filesScanned: 3, files: [{ path: 'a.go', declarations: ['1-9:function f', '10-20:function g'], matches: ['2:x (in 0)', '11:x (in 1)'], pagination: { total: 3 } }] } },
    { index: 0, data: { filesScanned: 7, files: [{ path: 'a.go', declarations: ['10-20:function g'], matches: ['12:x (in 0)'], readHits: 'readHits2' }] } },
  ];
  const late = [
    { index: 0, data: { filesScanned: 4, files: [{ path: 'a.go', declarations: ['1-9:function f'], matches: ['2:x (in 0)'], pagination: { total: 3 } }] } },
    { index: 0, data: { filesScanned: 7, files: [{ path: 'a.go', declarations: ['10-20:function g'], matches: ['11:x (in 0)', '12:x (in 0)'], readHits: 'readHits' }] } },
  ];
  const before = evidenceOf(early, { queries });
  const after = evidenceOf(late, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  assert.ok(![...before.keys()].some(item => item.includes('filesScanned')), 'scan progress is no evidence');
  assert.ok(before.has('q0 field /files/*/matchCount a.go = 3'), 'a file counts its hits over every page');
  // A first page holding one piece of a cut file states the file's count by its pagination total.
  const first = evidenceOf([early[0]], { queries });
  assert.ok(first.has('q0 field /files/*/matchCount a.go = 3') && evidenceOf([late[0]], { queries }).has('q0 field /files/*/matchCount a.go = 3'));
  // A hit that moves to another declaration loses its evidence.
  const moved = structuredClone(late);
  moved[1].data.files[0].declarations = ['10-30:function h'];
  assert.ok(missingFrom(before, evidenceOf(moved, { queries })).some(item => item.includes('a.go:11')));
});

test('a skipped number inside a raw window is its empty line; a request echo is no evidence', () => {
  const queries = [{ path: 'a.rs', owner: 'o', ref: 'abc' }];
  const shown = evidenceOf([{ index: 0, data: { content: '1:a\n2:\n3:b', owner: 'o', commitSha: 'abc' } }], { queries });
  const skipped = evidenceOf([{ index: 0, data: { content: '1:a\n3:b' } }], { queries });
  assert.deepEqual(missingFrom(shown, skipped), []);
  assert.ok(shown.has('q0 line a.rs:2\t') && skipped.has('q0 line a.rs:2\t'));
  // A view's gutter skips code, not empty lines; `--` ends a window.
  assert.ok(!evidenceOf([{ index: 0, data: { content: '1:a\n3:b' } }], { queries: [{ path: 'a.rs', view: 'symbols' }] }).has('q0 line a.rs:2\t'));
  assert.ok(!evidenceOf([{ index: 0, data: { content: '1:a\n--\n3:b' } }], { queries }).has('q0 line a.rs:2\t'));
});

test('a listing whose cut moved a hit to its readHits read still reaches it there, and its count is its hits', () => {
  const listing = (matches, extra = {}) => ({ index: 0, data: { files: [{ path: 'f.ts', matches, ...extra }] } });
  const whole = evidenceOf([listing(['3\ta', '9\tb', '12\tc'], { declarations: ['9\tfunction b (end 11)'] })]);
  const cut = evidenceOf([listing(['3:a', '12:c'], { matchCount: 3, matchedLines: [3, 9, 12] })]);
  const read = readHitsEvidence([{ index: 0, data: { path: 'f.ts', content: '8-x\n9:b\n10-y' } }], 0);
  assert.ok(whole.has('q0 field /files/*/matchCount f.ts = 3') && cut.has('q0 field /files/*/matchCount f.ts = 3'));
  assert.deepEqual(missingFrom(whole, new Map([...cut, ...read])), ['q0 decl f.ts:9 function (end 11)']);
  assert.ok(read.has('q0 hit f.ts:9') && !read.has('q0 hit f.ts:8'));
});

test('a declaration whose hits the candidate no longer lists is not due; one around a listed hit is', () => {
  const side = items => ({ pages: 1, chars: 0, all: items, first: items, listed: items, violations: [], rowErrors: [], partial: [] });
  const base = evidenceOf([{ index: 0, data: { files: [{ path: 'f.ts', matches: ['3\ta', '9\tb'], declarations: ['9\tfunction b (end 11)', '1\tsection (end 20)'] }] } }]);
  const moved = evidenceOf([{ index: 0, data: { files: [{ path: 'f.ts', matches: ['3:a'], matchCount: 2, matchedLines: [3, 9], declarations: ['1:section (end 20)'] }] } }]);
  const read = readHitsEvidence([{ index: 0, data: { path: 'f.ts', content: '9:b' } }], 0);
  const cand = { ...side(new Map([...moved, ...read])), listed: moved };
  assert.equal(compareCall({ tool: 'ghSearchCode', observeOn: which => (which === 'base' ? side(base) : cand) }).status, 'same');
  // A declaration around a hit the candidate still lists stays due.
  const kept = evidenceOf([{ index: 0, data: { files: [{ path: 'f.ts', matches: ['3:a', '9:b'] }] } }]);
  const lost = compareCall({ tool: 'ghSearchCode', observeOn: which => (which === 'base' ? side(base) : side(kept)) });
  assert.deepEqual(lost.lost, ['q0 decl f.ts:9 function (end 11)', 'q0 decl f.ts:1 section (end 20)']);
  // A declaration stated without its name on a listed line holds that line's text as its name, and the same
  // declaration named where its line is not listed matches it.
  const unnamed = evidenceOf([{ index: 0, data: { files: [{ path: 'm.md', matches: ['15:## Mojo Terminology', '17-x'], declarations: ['15:section (end 46)'] }] } }]);
  const named = evidenceOf([{ index: 0, data: { files: [{ path: 'm.md', matches: ['17:x'], declarations: ['15\tsection Mojo Terminology (end 46)'] }] } }]);
  assert.deepEqual(missingFrom(named, unnamed).filter(item => item.includes(' decl ')), []);
  assert.deepEqual(missingFrom(unnamed, named).filter(item => item.includes(' decl ')), []);
});

test('shared facts of a reply count for each row', () => {
  const rows = rowsOf({ shared: { data: { commitSha: 'abc' } }, results: [{ index: 0, data: { content: '1\ta' } }, { index: 1, data: { content: '1\tb', commitSha: 'def' } }] });
  const items = evidenceOf(rows);
  assert.ok(items.has('q0 field /commitSha = "abc"') && items.has('q1 field /commitSha = "def"'));
});

test('one build against itself is the same; smaller pages that still reach every line pass the reachable check', () => {
  const one = [page(lines(1, 6), 0)];
  assert.equal(compare(one, one).status, 'same');
  const paged = compare(one, [page(lines(1, 3), 0), page(lines(4, 6), 3)]);
  assert.deepEqual(paged.lost, []);
  assert.equal(paged.cand.pages, 2);
});

test('the -- rows between windows of one file are layout, not evidence', () => {
  const wide = [{ index: 0, data: { path: 'a.ts', content: '1\ta\n2\tb\n--\n9\tz' } }];
  const narrow = [
    { index: 0, data: { path: 'a.ts', content: '1\ta\n--' } },
    { index: 0, data: { path: 'a.ts', content: '2\tb\n--\n9\tz' } },
  ];
  assert.deepEqual(missingFrom(evidenceOf(wide), evidenceOf(narrow)), []);
  assert.ok(![...evidenceOf(wide).keys()].some(item => item.includes(' --')));
});

test('a candidate that drops one line fails, and the lost line is named', () => {
  const dropped = [1, 2, 3, 5, 6].map(n => `${n}\tline ${n}`).join('\n');
  const result = compare([page(lines(1, 6), 0)], [page(dropped, 0)]);
  assert.equal(result.status, 'lost');
  assert.deepEqual(result.lost, ['q0 line src/a.rs:4\tline 4']);
  assert.deepEqual(result.firstReplyLost, result.lost);
});

test('evidence moved behind a next fails the first-reply check unless the change is declared', () => {
  const base = [page(lines(1, 6), 0)];
  const cand = [page(lines(1, 3), 0), page(lines(4, 6), 3)];
  const moved = compare(base, cand);
  assert.equal(moved.status, 'lost');
  assert.deepEqual(moved.lost, []);
  assert.equal(moved.firstReplyLost.length, 3);
  const declared = compare(base, cand, [{ tool: 'localFetch', scope: 'firstReply', pattern: '^q0 line src/a\\.rs:', reason: 'smaller first page' }]);
  assert.equal(declared.status, 'same');
  assert.equal(declared.declared.length, 3);
  const wrongScope = compare(base, [page(lines(1, 3), 0)], [{ scope: 'firstReply', pattern: '.', reason: 'smaller first page' }]);
  assert.equal(wrongScope.status, 'lost', 'a first-reply declaration does not cover evidence that is unreachable');
});

test('what the base no longer returns on a second run is unstable, not lost', () => {
  let baseRuns = 0;
  const result = compareCall({
    tool: 'localFetch',
    observeOn: side => {
      if (side === 'cand') return observed([page(lines(1, 5), 0)]);
      baseRuns += 1;
      return observed([page(lines(1, baseRuns === 1 ? 6 : 5), 0)]);
    },
  });
  assert.equal(result.status, 'unstable');
  assert.deepEqual(result.lost, []);
  assert.equal(result.unstable.length, 1);
});

test('a candidate whose walk breaks the continuation contract fails; a call that fails on the base compares nothing', () => {
  const loop = [page(lines(1, 3), 0), { ...page(lines(1, 3), 0) }];
  assert.equal(compare([page(lines(1, 3), 0)], loop).status, 'lost');
  assert.ok(compare([page(lines(1, 3), 0)], loop).contract.length > 0);
  const refused = [{ errorCode: 'invalidInput', errorClass: 'correctInput', error: 'bad field' }];
  assert.equal(compare(refused, [page(lines(1, 3), 0)]).status, 'baseFailed');
  assert.equal(compare([page(lines(1, 3), 0)], refused).status, 'lost');
});

test('stored calls are taken once, without cursor calls, with the session home made neutral', () => {
  const { dir, cleanup } = scratch('extract');
  try {
    const manifest = roundIn(dir, { ids: ['Q1', 'Q2'] });
    const call = (name, input, reply = '{"results":[]}') => ({ name: `mcp__octocode__${name}`, input, reply });
    for (const id of manifest.sets.s.ids) {
      const run = runPath(manifest, 1, 's', id, 'tool');
      const home = path.join(dir, 'homes', id);
      storeRun(run, {
        home,
        steps: [
          { calls: [call('ghCloneRepo', { queries: [{ owner: 'o', repo: 'r' }] }, JSON.stringify({ results: [{ index: 0, data: { location: { path: `${home}/clones/o/r` } } }] })), call('localSearch', { queries: [{ repo: 'r', owner: 'o' }] })] },
          { calls: [call('localFetch', { queries: [{ path: `${home}/clones/o/r/a.ts` }] }), call('localFetch', { cursor: 'c1' })] },
          {},
        ],
      });
      storeRun(runPath(manifest, 1, 's', id, 'gh'), { steps: [{ calls: [{ name: 'Bash', input: { command: 'gh api x' }, reply: 'x' }] }, {}] });
    }
    const { calls, cursors } = extractCalls(manifest, ['tool']);
    assert.equal(cursors, manifest.sets.s.ids.length);
    assert.deepEqual(calls.map(one => one.tool), ['ghCloneRepo', 'localSearch', 'localFetch'], 'the same call in two sessions is one call');
    for (const one of calls) assert.equal(one.from.length, manifest.sets.s.ids.length);
    assert.deepEqual(calls.map(one => one.producer), [true, false, false]);
    assert.equal(calls[2].input.queries[0].path, `${HOME}/clones/o/r/a.ts`);
    assert.deepEqual(extractCalls(manifest, ['gh']).calls, [], 'a shell arm has no tool call to replay');
  } finally {
    cleanup();
  }
});

test('lspSearch and astSearch rows as objects and as line-first strings state the same evidence, in either direction', () => {
  const queries = [{ path: 'k.rs', operation: 'references' }, { path: 'k.rs', operation: 'callers' }, { path: 'src', operation: 'match' }, { path: 'k.rs', operation: 'workspaceSymbol' }];
  const objects = [
    { index: 0, data: { files: [{ path: 'k.rs', declarations: [{ symbolName: 'order', kind: 'function', line: 177, endLine: 202 }], matches: [{ line: 187, enclosing: 0, value: '    reorder(map);', role: 'call' }, { line: 9, value: 'x.run()', through: { symbolName: 'Run.go', line: 2, path: 'r.rs' } }] }] } },
    { index: 1, data: { files: [{ path: 'k.rs', matches: [{ symbolName: 'order', kind: 'function', line: 177, endLine: 202, sites: [{ line: 187, column: 21 }] }, { symbolName: 'f', kind: 'method', line: 7, endLine: 7, sites: [{ line: 9, column: 1 }, { line: 12 }], detail: 'fn f()' }] }] } },
    { index: 2, data: { files: [{ path: 'x.rs', declarations: ['1-4:function run'], matches: [{ line: 2, column: 5, endColumn: 15, value: 'let a = 1;', enclosing: 0, metavarRanges: { A: [{ text: 'a' }], B: [{ text: '1' }] } }] }] } },
    { index: 3, data: { matches: [{ symbolName: 'order_rows', kind: 'function', path: 'a/key_order.rs', line: 278, endLine: 295 }, { line: 2, column: 14, message: 'not assignable', severity: 'error' }] } },
  ];
  const strings = [
    { index: 0, data: { files: [{ path: 'k.rs', declarations: ['177-202:function order'], matches: ['187:    reorder(map); (in 0, role call)', '9:x.run() (through Run.go at r.rs:2)'] }] } },
    { index: 1, data: { files: [{ path: 'k.rs', matches: ['177-202:function order (at 187:21)', '7-7:method f (at 9:1|12, more {"detail":"fn f()"})'] }] } },
    { index: 2, data: { files: [{ path: 'x.rs', declarations: ['1-4:function run'], matches: ['2:let a = 1; (in 0, col 5, endcol 15, more {"metavarRanges":{"A":[{"text":"a"}],"B":[{"text":"1"}]}})'] }] } },
    { index: 3, data: { matches: ['278-295:function order_rows (path a/key_order.rs)', { line: 2, column: 14, message: 'not assignable', severity: 'error' }] } },
  ];
  const before = evidenceOf(objects, { queries });
  const after = evidenceOf(strings, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  // A string that drops a call site or a role loses evidence.
  const dropped = structuredClone(strings);
  dropped[1].data.files[0].matches[0] = '177-202:function order';
  dropped[0].data.files[0].matches[0] = '187:    reorder(map); (in 0)';
  assert.equal(missingFrom(before, evidenceOf(dropped, { queries })).length, 2);
});

test('a hit on its declaration\'s own line states the same evidence with or without its declares tag', () => {
  const queries = [{ path: 'k.rs', matchString: ['reorder'] }];
  const tagged = [{ index: 0, data: { files: [{ path: 'k.rs', declarations: ['254-274:function reorder', '160-164:struct Pass'], matches: ['254:fn reorder() { (declares 0)', '158:#[derive] (declares 1)'] }] } }];
  const bare = [{ index: 0, data: { files: [{ path: 'k.rs', declarations: ['254-274:function reorder', '160-164:struct Pass'], matches: ['254:fn reorder() {', '158:#[derive] (declares 1)'] }] } }];
  assert.deepEqual(missingFrom(evidenceOf(tagged, { queries }), evidenceOf(bare, { queries })), []);
  assert.deepEqual(missingFrom(evidenceOf(bare, { queries }), evidenceOf(tagged, { queries })), []);
  // A declares tag naming a declaration on another line stays evidence.
  const lost = structuredClone(bare);
  lost[0].data.files[0].matches[1] = '158:#[derive]';
  assert.equal(missingFrom(evidenceOf(tagged, { queries }), evidenceOf(lost, { queries })).length, 1);
});

test('a search view states the same evidence in {dir, files} groups and in folder groups, the root folder included', () => {
  const queries = [
    { path: 'src', matchString: ['fn'], view: 'files' },
    { path: '.', matchString: ['fn'], view: 'countMatches' },
    { path: 'src/a.ts', operation: 'references', view: 'files' },
  ];
  const dirs = [
    { index: 0, data: { matchCount: 3, files: [{ dir: 'src', files: ['a.ts', 'b.ts'] }] } },
    { index: 1, data: { matchCount: 7, files: [{ dir: '.', files: ['top.rs (1)', 'lib.rs (2)'] }, { dir: 'src/core', files: [{ name: 'a.rs', matchCount: 4, matchedLineCount: 3 }, 'b.rs (2, terms 1|1)'] }] } },
    { index: 2, data: { files: [{ dir: 'src', files: [{ name: 'a.ts', matchedLines: [3, 9] }, 'b.ts (lines 1)'] }] } },
  ];
  const folders = [
    { index: 0, data: { matchCount: 3, files: [{ 'src/': ['a.ts', 'b.ts'] }] } },
    { index: 1, data: { matchCount: 7, files: [{ './': ['top.rs (1)', 'lib.rs (2)'] }, { 'src/core/': [{ name: 'a.rs', matchCount: 4, matchedLineCount: 3 }, 'b.rs (2, terms 1|1)'] }] } },
    { index: 2, data: { files: [{ 'src/': ['a.ts (lines 3|9)', 'b.ts (lines 1)'] }] } },
  ];
  const before = evidenceOf(dirs, { queries });
  const after = evidenceOf(folders, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  assert.ok(after.has('q1 entry top.rs') && after.has('q1 entry src/core/a.rs') && after.has('q0 entry a.ts'), [...after.keys()].join('\n'));
  // A file that moves to another folder is lost.
  const moved = structuredClone(folders);
  moved[1].data.files[1] = { 'src/lib/': moved[1].data.files[1]['src/core/'] };
  assert.ok(missingFrom(before, evidenceOf(moved, { queries })).length > 0);
});

test('a count or files view states the same evidence as row objects and as entry strings, in either direction', () => {
  const queries = [{ path: 'src', matchString: ['fn'], view: 'countMatches' }, { path: 'k.rs', operation: 'references', view: 'files' }];
  const objects = [
    { index: 0, data: { matchCount: 7, files: [{ dir: 'src/core', files: [{ name: 'a.rs', matchCount: 4 }, { name: 'b.rs', matchCount: 2, termCounts: [1, 1] }] }, { path: 'src/main.rs', matchCount: 1 }] } },
    { index: 1, data: { files: [{ path: 'k.rs', matchedLines: [187, 240] }] } },
  ];
  const strings = [
    { index: 0, data: { matchCount: 7, files: [{ dir: 'src/core', files: ['a.rs (4)', 'b.rs (2, terms 1|1)'] }, 'src/main.rs (1)'] } },
    { index: 1, data: { files: ['k.rs (lines 187|240)'] } },
  ];
  const before = evidenceOf(objects, { queries });
  const after = evidenceOf(strings, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  // A changed count is lost.
  const miscounted = structuredClone(strings);
  miscounted[0].data.files[1] = 'src/main.rs (2)';
  assert.equal(missingFrom(before, evidenceOf(miscounted, { queries })).length, 1);
});

/** The two builds' replies of one call reduce alike in either direction; `dropped` (a fact removed) is still reported. */
const sameEvidence = (old, now, queries, dropped) => {
  const before = evidenceOf(old, { queries });
  const after = evidenceOf(now, { queries });
  assert.deepEqual(missingFrom(before, after), []);
  assert.deepEqual(missingFrom(after, before), []);
  if (dropped) assert.ok(missingFrom(before, evidenceOf(dropped, { queries })).length > 0, 'a dropped fact is still lost');
};

test('graphQuery node rows named by their id and values stated once on data state the same evidence', () => {
  const queries = [{ operation: 'callers', path: 'app', target: 'a.ts#f' }];
  const graph = { id: 'snap' };
  const old = [{ index: 0, data: { graph, rows: [
    { id: 'a.ts#Box.open', kind: 'method', depth: 1, edge: 'calls', sites: 2, confidence: 'high', via: 'local', path: 'a.ts', symbolName: 'open', line: 4 },
    { id: 'b.ts#run', kind: 'function', depth: 1, edge: 'calls', sites: 1, confidence: 'high', via: 'import', path: 'b.ts', symbolName: 'run', line: 9 },
  ] } }];
  const now = [{ index: 0, data: { graph, depth: 1, edge: 'calls', confidence: 'high', rows: [
    { id: 'a.ts#Box.open', kind: 'method', siteCount: 2, via: 'local', line: 4 },
    { id: 'b.ts#run', kind: 'function', siteCount: 1, via: 'import', line: 9 },
  ] } }];
  const dropped = structuredClone(now);
  delete dropped[0].data.rows[1].via;
  sameEvidence(old, now, queries, dropped);
});

test('graphQuery path hops, impact and witness edges, sites, cycles, basis and default rankings state the same evidence', () => {
  const graph = { id: 'snap' };
  const queries = [
    { operation: 'path', target: 'a.ts', to: 'c.ts' },
    { operation: 'impact', target: 'b.ts' },
    { operation: 'witnesses', target: 'a.ts#run' },
    { operation: 'cycles' },
    { operation: 'hubs' },
    { operation: 'map' },
  ];
  const hop = (id, line) => ({ id, kind: 'file', ...(line ? { edge: 'imports', via: 'static-import', edgeLine: line } : {}) });
  const old = [
    { index: 0, data: { graph, found: true, length: 2, path: [hop('a.ts'), hop('b.ts', 1), hop('c.ts', 3)] } },
    { index: 1, data: { graph, rows: [{ id: 'b.ts', depth: 0, risk: 'changed', confidence: 'high', via: 'changed' }, { id: 'a.ts', depth: 1, risk: 'direct', confidence: 'high', from: 'b.ts', edgeLine: 1, via: 'imports:static-import' }] } },
    { index: 2, data: { graph, evidence: 'syntax', coverage: { basis: 'syntax' }, from: 'a.ts#run', rows: [{ to: 'a.ts#helper', edge: 'calls', detail: 'local', path: 'a.ts', line: 4, confidence: 'high', sourceRange: { startByte: 153, endByte: 161 } }] } },
    { index: 3, data: { graph, rows: [{ size: 2, nodes: ['a.ts', 'b.ts'], runtime: true }] } },
    { index: 4, data: { graph, rankBy: 'fanIn of imports', rows: [{ id: 'b.ts', fanIn: 1, fanOut: 0, sites: 2 }] } },
    { index: 5, data: { graph, rankBy: 'pageRank of production imports, calls, uses and inherits between files, weighted by sites; an import cycle ranks as one node, split by its files\' pageRank', rows: [{ path: 'b.ts', rank: 0.5 }] } },
  ];
  const now = [
    { index: 0, data: { graph, found: true, hops: [hop('a.ts'), hop('b.ts', 1), hop('c.ts', 3)] } },
    { index: 1, data: { graph, confidence: 'high', rows: [{ id: 'b.ts', depth: 0, risk: 'changed' }, { id: 'a.ts', depth: 1, risk: 'direct', from: 'b.ts', edgeLine: 1, edge: 'imports', via: 'static-import' }] } },
    { index: 2, data: { graph, coverage: { basis: 'syntax' }, from: 'a.ts#run', rows: [{ to: 'a.ts#helper', edge: 'calls', via: 'local', path: 'a.ts', line: 4, confidence: 'high', column: 45, endColumn: 53 }] } },
    { index: 3, data: { graph, rows: [{ size: 2, nodes: ['a.ts', 'b.ts'], runtime: true, witness: [{ from: 'a.ts', line: 1 }, { from: 'b.ts', line: 1 }] }] } },
    { index: 4, data: { graph, rows: [{ id: 'b.ts', fanIn: 1, fanOut: 0, siteCount: 2 }] } },
    { index: 5, data: { graph, rows: [{ path: 'b.ts', rank: 0.5 }] } },
  ];
  const dropped = structuredClone(now);
  dropped[1].data.rows[1].via = 'type-import';
  sameEvidence(old, now, queries, dropped);
  // A ranking the request chose stays evidence.
  const chosen = [{ index: 0, data: { graph, rankBy: 'pageRank of imports weighted by sites', rows: [] } }];
  assert.equal(missingFrom(evidenceOf(chosen, { queries: [queries[4]] }), evidenceOf([{ index: 0, data: { graph, rows: [] } }], { queries: [queries[4]] })).length, 1);
});

test('a graph build of the path it was sent for and a snapshot\'s partial reason state the same evidence', () => {
  const queries = [{ path: 'app' }, { operation: 'stats', path: 'app' }];
  const old = [
    { index: 0, data: { graph: 'snap', root: 'app', counts: { nodes: 3 } } },
    { index: 1, data: { graph: { id: 'snap', isPartial: true, partialReasons: ['filesSkipped'] } } },
  ];
  const now = [
    { index: 0, data: { graph: 'snap', counts: { nodes: 3 } } },
    { index: 1, data: { graph: { id: 'snap', partialReasons: ['filesSkipped'] } } },
  ];
  const dropped = structuredClone(now);
  dropped[1].data.graph.partialReasons = [];
  sameEvidence(old, now, queries, dropped);
});

test('lspSearch receipts, anchor columns, hovers, declaration windows, workspace symbols and kinds state the same evidence', () => {
  const queries = [
    { operation: 'definition', path: 'lib.ts', symbolName: 'run', line: 130 },
    { operation: 'hover', path: 'lib.ts', symbolName: 'run', line: 129 },
    { operation: 'workspaceSymbol', path: 'lib.ts', symbolName: 'query' },
    { operation: 'documentSymbols', path: 'types.ts' },
    { operation: 'callers', path: 'main.go', symbolName: 'Append', line: 172 },
  ];
  const old = [
    { index: 0, data: { lsp: { serverAvailable: true, level: 'server', provider: 'definitionProvider', analysisContext: { diagnostics: 'errors', errorCount: 2 } }, resolvedSymbol: { foundAtCharacter: 17, foundAtLine: 129, alternatives: [{ foundAtLine: 143, foundAtCharacter: 9 }] }, files: [{ path: 'lib.ts', matches: [{ line: 129, value: '128:/** doc */\n129:export function run() {\n130:  go();\n131:}' }] }] } },
    { index: 1, data: { path: 'lib.ts', hover: { contents: 'function run(): void', line: 129, column: 17, path: 'lib.ts' } } },
    { index: 2, data: { matches: [{ symbolName: 'query', kind: 'method', containerName: 'Saved', path: 'api.ts', line: 208 }, { symbolName: 'query', kind: 'variable', path: 'lib.ts', line: 3 }] } },
    { index: 3, data: { symbols: ['10:typeAlias Confidence', '15-21:interface Loc', '16:  field path'] } },
    { index: 4, data: { files: [{ path: 'main.go', matches: [{ symbolName: 'createBlocks', kind: 'function', line: 87, sites: [{ line: 172, column: 22 }] }] }] } },
  ];
  const now = [
    { index: 0, data: { lsp: { analysisContext: { diagnostics: 'errors', errorCount: 2 } }, resolvedSymbol: { foundAtColumn: 17, foundAtLine: 129, alternatives: [{ foundAtLine: 143, foundAtColumn: 9 }] }, files: [{ path: 'lib.ts', matches: ['128-/** doc */\n129:export function run() {\n130-  go();\n131-}'] }] } },
    { index: 1, data: { hover: { contents: 'function run(): void', line: 129, column: 17 } } },
    { index: 2, data: { files: [{ path: 'api.ts', matches: [{ symbolName: 'query', kind: 'method', containerName: 'Saved', line: 208 }] }, { path: 'lib.ts', matches: [{ symbolName: 'query', kind: 'variable', line: 3 }] }] } },
    { index: 3, data: { symbols: ['10:type Confidence', '15-21:interface Loc', '16:  property path'] } },
    { index: 4, data: { files: [{ path: 'main.go', matches: ['87-120:function createBlocks (at 172:22)'] }] } },
  ];
  const dropped = structuredClone(now);
  dropped[0].data.lsp = {};
  sameEvidence(old, now, queries, dropped);
});

// K-gh shape round: each GitHub and package tool's old and new reply forms reduce to the same evidence; a fact the
// new form drops outright still shows as lost (and is declared in the replay, never hidden here).

test('ghGetFileContent misses, blocks and counts state the same evidence in either form', () => {
  const queries = [
    { owner: 'o', repo: 'r', path: 'a.ts', matchString: ['alpha', 'gamma'] },
    { owner: 'o', repo: 'r', path: 'b.ts', matchString: ['absent'] },
    { owner: 'o', repo: 'r', path: 'c.ts', matchString: ['let v'], block: true },
  ];
  const old = [
    { index: 0, data: { content: '1:alpha one\n3:alpha three\n', warnings: ['1 of 2 matchString entries matched nothing: "gamma".'], totalLines: 3, selectedMatchCount: 2 } },
    { index: 1, status: 'empty', data: { content: '', totalLines: 199, matchNotFound: true } },
    { index: 2, data: { content: '8-fn main() {\n9:    let v = 1;\n10-}\n', blocks: [{ symbolName: 'main', line: 8, endLine: 10, docStartLine: 7 }] } },
  ];
  const now = [
    { index: 0, data: { content: '1:alpha one\n3:alpha three\n', matchNotFound: ['gamma'], totalLines: 3 } },
    { index: 1, status: 'empty', data: { totalLines: 199 } },
    { index: 2, data: { content: '8-fn main() {\n9:    let v = 1;\n10-}\n', blocks: ['8-10:- main (doc 7)'] } },
  ];
  const dropped = structuredClone(now);
  dropped[2].data.blocks = [];
  sameEvidence(old, now, queries, dropped);
});

test('ghSearchCode hit counts, unlisted hits and the index sentence state the same evidence in either form', () => {
  const queries = [{ owner: 'o', repo: 'r', keywords: ['needle'] }, { owner: 'o', repo: 'r', keywords: ['zzqq'] }];
  const old = [
    { index: 0, data: { files: [{ path: 'a.rs', matches: ['3:needle(3)', '6:needle(6)'], matchedLines: [3, 6, 9, 12], matchCount: 4 }] } },
    { index: 1, data: { files: [], coverage: { state: 'complete', reason: "complete over GitHub's default-branch code index; a file it does not index was not searched" } } },
  ];
  const now = [
    { index: 0, data: { files: [{ path: 'a.rs', matches: ['3:needle(3)', '6:needle(6)'], matchedLines: [9, 12] }] } },
    { index: 1, data: { files: [], coverage: { state: 'complete' } } },
  ];
  const dropped = structuredClone(now);
  dropped[0].data.files[0].matchedLines = [9];
  sameEvidence(old, now, queries, dropped);
});

test('ghSearchRepo repository lines and values stated once state the same evidence as row objects', () => {
  const queries = [{ operation: 'search', keywords: ['tool'], fields: ['stars', 'defaultBranch', 'language', 'description'] }];
  const old = [{ index: 0, data: {
    repositories: [
      { owner: 'o', repo: 'alpha', stars: 5, defaultBranch: 'main', language: 'Rust', description: 'First: tool' },
      { owner: 'o', repo: 'beta', stars: 3, defaultBranch: 'main', language: 'Rust', description: 'Second' },
    ],
    isPartial: true, warnings: ['GitHub matched 5000 repository results; the first 1000 are reachable.'],
  } }];
  const now = [{ index: 0, data: {
    owner: 'o', defaultBranch: 'main', language: 'Rust',
    repositories: ['alpha stars=5: First: tool', 'beta stars=3: Second'],
    partialReasons: ['providerResultCap'], warnings: ['GitHub matched 5000 repository results; the first 1000 are reachable.'],
  } }];
  const dropped = structuredClone(now);
  dropped[0].data.repositories[1] = 'beta: Second';
  sameEvidence(old, now, queries, dropped);
});

test('a ghSearchRepo owner the request names, stated once on the page or left to the request, is the same evidence', () => {
  const queries = [{ operation: 'get', owner: 'axios', repo: 'axios', fields: ['stars', 'description'] }];
  const old = [{ index: 0, data: { owner: 'axios', repositories: [{ repo: 'axios', stars: 109533, description: 'Promise based HTTP client' }] } }];
  const now = [{ index: 0, data: { repositories: ['axios stars=109533: Promise based HTTP client'] } }];
  const before = evidenceOf(old, { queries });
  const after = evidenceOf(now, { queries });
  assert.deepEqual([missingFrom(before, after), missingFrom(after, before)], [[], []]);
  // A page owner the request does not name stays evidence of every row.
  const search = { queries: [{ operation: 'search', keywords: ['click'] }] };
  const other = [{ index: 0, data: { owner: 'pallets', repositories: [{ repo: 'click', stars: 1 }] } }];
  const ownerless = [{ index: 0, data: { repositories: [{ repo: 'click', stars: 1 }] } }];
  assert.equal(missingFrom(evidenceOf(other, search), evidenceOf(ownerless, search)).length, 1);
});

test('ghSearchHistory picks as lines state the same evidence as pick objects; a non-default base stays evidence', () => {
  const queries = [{ operation: 'pullRequest', owner: 'o', repo: 'r', keywords: ['warmup'], fields: ['number', 'title', 'author', 'mergedAt', 'baseRef'] }];
  const old = [{ index: 0, data: { pullRequests: [
    { number: 1, title: 'perf: fast', author: 'ada', mergedAt: '2026-10-01T08:54:37Z', baseRef: 'v4' },
    { number: 2, title: 'fix', author: 'bob', state: 'merged', mergedAt: '2026-10-02T00:00:00Z' },
  ] } }];
  const now = [{ index: 0, data: { pullRequests: ['1 - ada merged@2026-10-01T08:54:37Z base=v4: perf: fast', '2 - bob merged@2026-10-02T00:00:00Z: fix'] } }];
  const dropped = structuredClone(now);
  dropped[0].data.pullRequests[0] = '1 - ada merged@2026-10-01T08:54:37Z: perf: fast';
  sameEvidence(old, now, queries, dropped);
});

test('ghGetHistoryItem change strings, comment spans, bot marks, states, counts and commit people state the same evidence', () => {
  const queries = [{ operation: 'pullRequest', owner: 'o', repo: 'r', number: 1 }, { operation: 'commit', owner: 'o', repo: 'r', ref: 'a'.repeat(40) }];
  const old = [
    { index: 0, data: { pullRequests: [{ number: 1, state: 'merged', mergedAt: '2026-01-01T00:00:00Z', commentsCount: 1,
      files: [{ path: 'src/a.rs', status: 'modified', additions: 9, deletions: 3, patch: '1\t+a' }, { path: 'big.bin', status: 'added', additions: 0, deletions: 0, isPartial: true, patchUnavailable: 'binary' }],
      comments: [{ id: '1', author: 'renovate[bot]', bot: true, body: 'b' }],
      reviewComments: [{ id: '2', author: 'amy', path: 'src/a.rs', startLine: 684, line: 687, body: 'c' }] }] } },
    { index: 1, data: { commitSha: 'a'.repeat(40), author: { name: 'Ada', email: 'a@x', login: 'ada', authoredAt: '2024-01-01T00:00:00Z' }, message: 'fix' } },
  ];
  const now = [
    { index: 0, data: { pullRequests: [{ number: 1, mergedAt: '2026-01-01T00:00:00Z',
      files: [{ path: 'src/a.rs', change: 'M +9 -3', patch: '1\t+a' }, { path: 'big.bin', change: 'A +0 -0', patchUnavailable: 'binary' }],
      comments: [{ id: '1', author: 'renovate[bot]', body: 'b' }],
      reviewComments: [{ id: '2', author: 'amy', path: 'src/a.rs', line: 684, endLine: 687, body: 'c' }] }], partialReasons: ['patchUnavailable'] } },
    { index: 1, data: { commitSha: 'a'.repeat(40), author: 'ada (Ada <a@x>)', authoredAt: '2024-01-01T00:00:00Z', message: 'fix' } },
  ];
  const before = evidenceOf(old, { queries });
  const after = evidenceOf(now, { queries });
  // The commit's git name and email stay on the one-line person: nothing is lost either way.
  assert.deepEqual(missingFrom(before, after), []);
  // A person line without a login, or with a name equal to its login, states what the object states.
  for (const [object, line] of [
    [{ name: 'Ada L', email: 'a@x' }, 'Ada L <a@x>'],
    [{ name: 'ada', login: 'ada' }, 'ada'],
    [{ login: 'ada', email: 'a@x' }, 'ada (<a@x>)'],
  ]) {
    const was = evidenceOf([{ index: 0, data: { commitSha: 'a'.repeat(40), committer: object } }], { queries });
    const is = evidenceOf([{ index: 0, data: { commitSha: 'a'.repeat(40), committer: line } }], { queries });
    assert.deepEqual([missingFrom(was, is), missingFrom(is, was)], [[], []], line);
  }
  const lost = missingFrom(after, before);
  assert.deepEqual(lost.filter(item => !item.includes('partialReasons')), []);
});

test('ghCloneRepo flat rows state the same evidence as the location wrapper', () => {
  const queries = [{ owner: 'o', repo: 'r', paths: ['src'] }];
  const old = [{ index: 0, data: { bytes: 34, files: 4, location: { path: '/h/clones/o/r/abc', commitSha: 'a'.repeat(40), paths: ['src'], symlinks: ['CLAUDE.md'], clonedAt: '2026-12-05T02:04:57Z', reused: false, lspTrustFetchedCode: false } } }];
  const now = [{ index: 0, data: { bytes: 34, fileCount: 4, path: '/h/clones/o/r/abc', commitSha: 'a'.repeat(40), symlinks: ['CLAUDE.md'] } }];
  const dropped = structuredClone(now);
  delete dropped[0].data.symlinks;
  sameEvidence(old, now, queries, dropped);
});

test('securityCheck check maps, advisory lines, CVE names, commits, read days and trimmed references state the same evidence', () => {
  const queries = [{ operation: 'package', ecosystem: 'npm', packageName: 'demo', version: '1.0.0' }, { operation: 'advisory', id: 'GHSA-a', view: 'details' }];
  const refs = n => Array.from({ length: n }, (_, at) => ({ type: 'WEB', url: `https://example/${at}` }));
  const old = [
    { index: 0, data: { advisories: [{ id: 'GHSA-a', summary: 'Pollution: merge', aliases: ['CVE-2024-0001', 'PYSEC-1'], cves: ['CVE-2024-0001'], severity: 'high', fixedIn: ['1.0.1'], link: 'https://osv.dev/vulnerability/GHSA-a' }],
      repository: { owner: 'o', repo: 'r', readOn: '2026-12-05' }, sources: [{ source: 'github', status: 'found', readOn: '2026-12-05' }],
      scorecard: { score: 4.7, scoredAt: '2026-08-24', owner: 'o', repo: 'r', commit: 'c'.repeat(40), checks: [{ name: 'Code-Review', score: 7 }] } } },
    { index: 1, data: { advisories: [
      { id: 'GHSA-a', link: 'https://osv.dev/vulnerability/GHSA-a', summary: 'S', details: 'D', references: refs(14) },
      { id: 'GHSA-a', link: 'https://github.com/advisories/GHSA-a', summary: 'S', details: 'D', textSameAs: 'https://osv.dev/vulnerability/GHSA-a', references: refs(15) },
    ] } },
  ];
  const now = [
    { index: 0, data: { advisories: ['GHSA-a aliases=PYSEC-1 cves=CVE-2024-0001 severity=high fixedIn=1.0.1: Pollution: merge'],
      repository: { owner: 'o', repo: 'r', observedAt: '2026-12-05' }, sources: [{ source: 'github', status: 'found' }],
      scorecard: { score: 4.7, scoredAt: '2026-08-24', commitSha: 'c'.repeat(40), checks: { 'Code-Review': 7 } } } },
    { index: 1, data: { advisories: [
      { id: 'GHSA-a', summary: 'S', details: 'D', references: refs(14) },
      { id: 'GHSA-a', link: 'https://github.com/advisories/GHSA-a', textSameAs: 'https://osv.dev/vulnerability/GHSA-a', references: [refs(15)[14]] },
    ] } },
  ];
  const dropped = structuredClone(now);
  dropped[0].data.scorecard.checks = {};
  // The old details twin restated its text; the new one points at it (textSameAs) in both forms here.
  old[1].data.advisories[1] = { id: 'GHSA-a', link: 'https://github.com/advisories/GHSA-a', textSameAs: 'https://osv.dev/vulnerability/GHSA-a', references: refs(15) };
  sameEvidence(old, now, queries, dropped);
});

test('artifactSearch states a release commit as commitSha, the same evidence as a ref holding it', () => {
  const queries = [{ operation: 'resolve', ecosystem: 'go', packageName: 'github.com/o/r/v2', version: 'v2.3.0' }];
  const sha = '825555f65f6e46e06a89d7cad2bc738adaf9344a';
  const old = [{ index: 0, data: { artifacts: [{ owner: 'o', repo: 'r', ref: sha, verification: 'tag', releaseTag: 'v2.3.0' }] } }];
  const now = [{ index: 0, data: { artifacts: [{ owner: 'o', repo: 'r', commitSha: sha, verification: 'tag', releaseTag: 'v2.3.0' }] } }];
  const dropped = structuredClone(now);
  delete dropped[0].data.artifacts[0].commitSha;
  sameEvidence(old, now, queries, dropped);
});

test('a Markdown hit moved to a readHits follow-up read keeps its outer section via the [hits] lead', () => {
  const queries = [{ owner: 'o', repo: 'r', keywords: ['token'] }];
  const whole = [
    {
      index: 0,
      data: {
        files: [
          {
            path: 'docs/GUIDE.md',
            declarations: ['1-40:section Guide', '10-40:section Install'],
            matches: ['5:outer token', '20:inner token'],
          },
        ],
      },
    },
  ];
  const cut = [
    {
      index: 0,
      data: {
        files: [
          {
            path: 'docs/GUIDE.md',
            matchCount: 2,
            matchedLines: [5, 20],
            declarations: ['10-40:section Install'],
            matches: ['20:inner token'],
            readHits: 'readHits',
          },
        ],
        next: { readHits: { tool: 'ghGetFileContent', input: { cursor: 'c1' } } },
      },
    },
  ];
  const followUp = [
    {
      index: 0,
      data: {
        path: 'docs/GUIDE.md',
        content: '[hits]\n1-40:Guide (hits 5)\n--\n5:outer token\n',
      },
    },
  ];
  const base = evidenceOf(whole, { queries });
  const cand = new Map(evidenceOf(cut, { queries }));
  for (const [item, texts] of readHitsEvidence(followUp, 0)) cand.set(item, [...(cand.get(item) ?? []), ...texts]);
  assert.deepEqual(missingFrom(base, cand), []);
});

test('localSearch matchKeys map and removed clientWaits state the same evidence as earlier rows', () => {
  const queries = [{ path: '.', matchString: ['vite'] }];
  const old = [
    {
      index: 0,
      data: {
        clientWaits: [{ kind: 'quotaPacing', ms: 42 }],
        files: [
          {
            path: 'package.json',
            matches: ['221:"vite": "^7.0.0"'],
            matchKeys: [{ line: 221, keyPath: 'devDependencies.vite' }],
          },
        ],
      },
    },
  ];
  const now = [
    {
      index: 0,
      data: {
        files: [
          {
            path: 'package.json',
            matches: ['221:"vite": "^7.0.0"'],
            matchKeys: { '221': 'devDependencies.vite' },
          },
        ],
      },
    },
  ];
  const dropped = structuredClone(now);
  delete dropped[0].data.files[0].matchKeys;
  sameEvidence(old, now, queries, dropped);
});
