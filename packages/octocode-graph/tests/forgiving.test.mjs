// Loosely typed queries are read as one exact query, and the answer says how; several readings give candidates.
import assert from 'node:assert/strict';
import test from 'node:test';
import { editDistance, nearest, readQuery } from '../src/runtime/query-forgiving.ts';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { METRICS } from '../src/runtime/query-ops.ts';
import { formatResult, runQuery } from '../src/runtime/query.ts';

const OPS = ['search', 'about', 'critical', 'files', 'impact', 'deps', 'dependents', 'path', 'cycle', 'order', 'trace', 'community', 'callers', 'callees', 'top'];
const read = (text) => readQuery(text.split(' '), OPS);

test('op typos, synonyms and questions read as the one op they name', () => {
  for (const [text, as] of [['serach x', 'search x'], ['calers x', 'callers x'], ['dependencies a.ts', 'deps a.ts'], ['cycles a.ts', 'cycle a.ts'], ['who calls x', 'callers x'], ['who imports a.ts', 'dependents a.ts']])
    assert.equal(read(text).tokens.join(' '), as, text);
  assert.match(read('cycles a.ts').notes[0], /"cycles" read as cycle/);
  // An exact op is never rewritten.
  assert.deepEqual(read('deps a.ts').notes, []);
});

test('filler words drop, keywords and free text stay', () => {
  assert.equal(read('callers of x').tokens.join(' '), 'callers x');
  assert.equal(read('path from a.ts to b.ts').tokens.join(' '), 'path a.ts b.ts');
  assert.equal(read('top in 3').tokens.join(' '), 'top inweight 3');
  assert.equal(read('top pr').tokens.join(' '), 'top pagerank');
  assert.equal(read('search run to completion').tokens.join(' '), 'search run to completion');
  // A filler word that is the last argument is the argument itself.
  assert.equal(read('callers to').tokens.join(' '), 'callers to');
  assert.equal(read('critical function').tokens.join(' '), 'critical functions');
});

test('an op close to two ops is not guessed: both come back as queries', () => {
  const r = readQuery(['calles', 'x'], OPS);
  assert.deepEqual(r.candidates?.toSorted(), ['callees x', 'callers x']);
});

test('edit distance counts a transposition once and short words get no tolerance', () => {
  assert.equal(editDistance('runqeury', 'runquery'), 1);
  assert.deepEqual(nearest('abc', ['abd']).best, []);
  assert.deepEqual(nearest('runQeury', ['runQuery', 'runQueries', 'rerun']).best, ['runQuery']);
});

test('a misspelled name with one near match answers, and says how it was read', () => {
  const file = (id) => ({ id, label: id, chunk: 'a' });
  const D = { files: [file('a/lib.ts'), file('a/main.ts')], imports: [{ source: 'a/main.ts', target: 'a/lib.ts', line: 1, lines: [1], confidence: 'high', test: false }], symbols: [{ id: 'a/lib.ts#runQuery', file: 'a/lib.ts', name: 'runQuery', kind: 'function', line: 3 }], calls: [{ source: 'a/main.ts#main', target: 'a/lib.ts#runQuery', line: 2, lines: [2], count: 1, confidence: 'high', via: 'graph', test: false }] };
  computeMetrics(D);
  const r = runQuery(D, 'callers of runQeury');
  assert.equal(r.ok, true, r.error);
  assert.deepEqual(r.readAs, { query: 'callers a/lib.ts#runQuery', notes: ['dropped "of"', 'no name is "runQeury": read as a/lib.ts#runQuery'] });
  assert.match(formatResult(r), /^read as: callers a\/lib\.ts#runQuery/);
  assert.equal(runQuery(D, 'dependents a/libb.ts').rows[0].id, 'a/main.ts');
  assert.equal(runQuery(D, 'about zzzz').ok, false);
});

test('a typo in a phrase form reads as the op the phrase names', () => {
  for (const [text, as] of [['whoo calls x', 'callers x'], ['who cals x', 'callers x'], ['waht imports a.ts', 'dependents a.ts'], ['what usse a.ts', 'dependents a.ts']])
    assert.equal(read(text).tokens.join(' '), as, text);
  assert.match(read('whoo calls x').notes[0], /"whoo calls" read as callers/);
  // A phrase typo that is as near a single op is not guessed: both readings come back as queries.
  assert.deepEqual(readQuery(['whot', 'calls', 'x'], [...OPS, 'hot']).candidates?.toSorted(), ['callers x', 'hot calls x']);
  // An exact op stays the op, even before a phrase verb.
  assert.equal(readQuery(['why', 'calls', 'x'], [...OPS, 'why']).tokens.join(' '), 'why calls x');
});

test('a ranking phrase reads its metric and count wherever they stand', () => {
  for (const [text, as] of [['rank files by pagerank top 5', 'top pagerank 5'], ['top 5 files by betweenness', 'top betweenness 5'], ['rank by pr', 'top pagerank'], ['top 10 by fan-in --runtime', 'top inweight 10 --runtime'], ['rank files in src by core', 'top core'], ['top 3 by pagerank --group depth', 'top pagerank 3 --group depth']])
    assert.equal(read(text).tokens.join(' '), as, text);
  assert.ok(read('rank files by pagerank top 5').notes.some(n => /dropped "files", "by", "top"/.test(n)), read('rank files by pagerank top 5').notes.join('; '));
  // The canonical form is never rewritten.
  assert.deepEqual(read('top pagerank 5').notes, []);
  assert.deepEqual(read('top pagerank --group dir').notes, []);
  // Two metrics are two readings: nothing is answered, both come back.
  assert.deepEqual(read('rank by pagerank and betweenness').candidates?.toSorted(), ['top betweenness', 'top pagerank']);
});

test('a metric word is read only where it names the metric: a nickname first or after "by", never after "in"', () => {
  const isMetric = (t) => Object.hasOwn(METRICS, t.toLowerCase());
  // Elsewhere a nickname such as `in`, `out` or `between` is the plain word it also is, and any metric word a connecting
  // word introduces is a place (`in core`): no metric is read, so `top` refuses with the metric list instead of
  // ranking by a metric nobody asked for.
  for (const text of ['top 5 files in src', 'rank files in src', 'top 10 files out of 22', 'top 5 between a and b', 'top 5 pr', 'top 5 files in core', 'rank files from depth']) {
    const r = read(text);
    assert.equal(r.candidates, undefined, text);
    // `top` reads its metric from its first argument.
    assert.ok(!isMetric(r.tokens[1]), `${text} -> ${r.tokens.join(' ')}`);
  }
  // In the metric's place it is the metric.
  for (const [text, as] of [['top in 3', 'top inweight 3'], ['top 5 by in', 'top inweight 5'], ['rank files by out', 'top outweight'], ['top 5 files by between in src', 'top betweenness 5'], ['top --runtime pr 5', 'top pagerank 5 --runtime']])
    assert.equal(read(text).tokens.join(' '), as, text);
  // A nickname in its place is as explicit as a full name: with another metric both come back.
  assert.deepEqual(read('top pr 5 by betweenness').candidates?.toSorted(), ['top betweenness 5', 'top pagerank 5']);
  const file = (id) => ({ id, label: id, chunk: 'a' });
  const D = { files: [file('src/a.ts'), file('src/b.ts')], imports: [{ source: 'src/a.ts', target: 'src/b.ts', line: 1, lines: [1], confidence: 'high', test: false }], symbols: [], calls: [] };
  computeMetrics(D);
  const r = runQuery(D, 'top 5 files in src');
  assert.equal(r.ok, false);
  assert.match(r.error, new RegExp(`top needs a metric: ${Object.values(METRICS).join(', ')}`));
});

test('typed phrases answer through runQuery with the reading shown', () => {
  const file = (id) => ({ id, label: id, chunk: 'a' });
  const D = { files: [file('a/lib.ts'), file('a/main.ts')], imports: [{ source: 'a/main.ts', target: 'a/lib.ts', line: 1, lines: [1], confidence: 'high', test: false }], symbols: [{ id: 'a/lib.ts#runQuery', file: 'a/lib.ts', name: 'runQuery', kind: 'function', line: 3 }], calls: [{ source: 'a/main.ts#main', target: 'a/lib.ts#runQuery', line: 2, lines: [2], count: 1, confidence: 'high', via: 'graph', test: false }] };
  computeMetrics(D);
  const callers = runQuery(D, 'whoo calls runQeury');
  assert.equal(callers.ok, true, callers.error);
  assert.equal(callers.readAs.query, 'callers a/lib.ts#runQuery');
  assert.deepEqual(callers.readAs.notes, ['"whoo calls" read as callers', 'no name is "runQeury": read as a/lib.ts#runQuery']);
  const ranked = runQuery(D, 'rank files by pagerank top 1');
  assert.equal(ranked.ok, true, ranked.error);
  assert.equal(ranked.readAs.query, 'top pagerank 1');
  assert.equal(ranked.rows.length, 1);
  assert.match(formatResult(ranked), /^read as: top pagerank 1/);
  const both = runQuery(D, 'rank by pagerank and betweenness');
  assert.equal(both.ok, false);
  assert.match(both.error, /one metric and one count; this query names pagerank, betweenness; re-run one/);
  assert.deepEqual(both.candidates.map(c => c.query).toSorted(), ['top betweenness', 'top pagerank']);
});

test('punctuation around a word never hides it: a metric, count, op or name reads as the bare word', () => {
  // A comma after the metric hid it: `top` refused with "top needs a metric".
  assert.equal(read('rank files by pagerank, top 3').tokens.join(' '), 'top pagerank 3');
  // A canonical query keeps its count: before, "5." dropped and `top` ranked its default 20.
  for (const text of ['top pagerank 5.', 'top pagerank 5?', 'top pagerank: 5', '(top) pagerank 5!']) {
    const r = read(text);
    assert.equal(r.tokens.join(' '), 'top pagerank 5', text);
    assert.ok(!r.notes.some(n => n.startsWith('dropped "')), `${text}: ${r.notes.join('; ')}`);
  }
  // Every metric a ranking phrase names is a candidate, punctuated or not.
  assert.deepEqual(read('rank files by pagerank, betweenness top 3').candidates?.toSorted(), ['top betweenness 3', 'top pagerank 3']);
  // A connecting word still makes a metric word a place, and a nickname elsewhere is the plain word it is.
  for (const text of ['top 5 files in core.', 'top 5 files in src.', 'top 5 files, in core', 'top 5, files in src']) {
    const r = read(text);
    assert.equal(r.candidates, undefined, text);
    assert.ok(!Object.hasOwn(METRICS, (r.tokens[1] ?? '').toLowerCase()), `${text} -> ${r.tokens.join(' ')}`);
  }
  // Every reading, not only top: an op, a phrase, a connecting word, a form and a walk's count.
  for (const [text, as] of [['callers: x', 'callers x'], ['who calls, x', 'callers x'], ['whoo, calls x', 'callers x'], ['callers of: x', 'callers x'], ['critical functions, 5.', 'critical functions 5'], ['impact a.ts depth 2.', 'impact a.ts depth 2'], ['overview (3)', 'overview 3'], ['serach: x', 'search x']])
    assert.equal(read(text).tokens.join(' '), as, text);
  // The answer says how: the words read without their punctuation.
  assert.match(read('top pagerank 5.').notes.join('; '), /punctuation.*"5\."/);
  // A word that is not one the reader knows keeps its punctuation: a name as written is tried first (`empty?`), free
  // text stays as typed, and a word of punctuation alone is left as it is.
  for (const text of ['callers empty?', 'search run to completion.', 'trace a.ts foo.', '?'])
    assert.equal(read(text).tokens.join(' '), text, text);
});

test('every metric name and count reads with punctuation attached, and a canonical query keeps its count', () => {
  for (const name of Object.keys(METRICS))
    for (const mark of [',', '.', '?', ':']) {
      for (const [text, as] of [[`top ${name}${mark} 3`, `top ${name} 3`], [`top ${name} 3${mark}`, `top ${name} 3`], [`rank files by ${name}${mark} top 3`, `top ${name} 3`], [`top 3 files by ${name}${mark}`, `top ${name} 3`], [`top ${name} all${mark}`, `top ${name} all`]]) {
        const r = read(text);
        assert.equal(r.candidates, undefined, text);
        assert.equal(r.tokens.join(' '), as, text);
      }
      // Two metric names, either punctuated, are two readings.
      const other = Object.keys(METRICS).find(m => m !== name);
      assert.deepEqual(read(`rank files by ${name}${mark} ${other} top 3`).candidates?.toSorted(), [`top ${name} 3`, `top ${other} 3`].toSorted(), `${name}${mark}`);
    }
});

test('punctuated rankings and names answer through runQuery with their count and the reading shown', () => {
  const file = (id) => ({ id, label: id, chunk: 'a' });
  const D = { files: [file('a/lib.ts'), file('a/main.ts'), file('a/util.ts')], imports: [{ source: 'a/main.ts', target: 'a/lib.ts', line: 1, lines: [1], confidence: 'high', test: false }, { source: 'a/lib.ts', target: 'a/util.ts', line: 1, lines: [1], confidence: 'high', test: false }], symbols: [{ id: 'a/lib.ts#runQuery', file: 'a/lib.ts', name: 'runQuery', kind: 'function', line: 3 }, { id: 'a/lib.ts#runQuerys', file: 'a/lib.ts', name: 'runQuerys', kind: 'function', line: 9 }], calls: [{ source: 'a/main.ts#main', target: 'a/lib.ts#runQuery', line: 2, lines: [2], count: 1, confidence: 'high', via: 'graph', test: false }] };
  computeMetrics(D);
  for (const text of ['top pagerank 2.', 'top pagerank 2?', 'rank files by pagerank, top 2']) {
    const r = runQuery(D, text);
    assert.equal(r.ok, true, `${text}: ${r.error}`);
    assert.equal(r.rows.length, 2, text);
    assert.equal(r.readAs?.query, 'top pagerank 2', text);
  }
  const both = runQuery(D, 'rank files by pagerank, betweenness top 2');
  assert.equal(both.ok, false);
  assert.deepEqual(both.candidates.map(c => c.query).toSorted(), ['top betweenness 2', 'top pagerank 2']);
  // A punctuated name reads as the bare name before near names: `runQuery?` is as near `runQuerys` as `runQuery`.
  const callers = runQuery(D, 'who calls runQuery?');
  assert.equal(callers.ok, true, callers.error);
  assert.equal(callers.readAs.query, 'callers runQuery');
  assert.ok(callers.readAs.notes.some(n => /punctuation.*"runQuery\?"/.test(n)), callers.readAs.notes.join('; '));
  // Every punctuated name in the query, not only the first.
  const path = runQuery(D, 'path from a/main.ts, to a/util.ts.');
  assert.equal(path.ok, true, path.error);
  assert.equal(path.readAs.query, 'path a/main.ts a/util.ts');
  const impact = runQuery(D, 'impact (a/util.ts)');
  assert.equal(impact.ok, true, impact.error);
  assert.equal(impact.readAs.query, 'impact a/util.ts');
});
