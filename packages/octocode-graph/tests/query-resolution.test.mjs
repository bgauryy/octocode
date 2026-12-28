// Symbol resolution by qualified suffix and overloads, C prototype → definition, search honesty and text rows.
import assert from 'node:assert/strict';
import test from 'node:test';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { formatResult, runQuery } from '../src/runtime/query.ts';

const file = (id, language) => ({ id, label: id.split('/').pop(), chunk: 'r', language });
const sym = (id, name, extra = {}) => ({ id, file: id.split('#')[0], name, kind: 'method', line: 3, endLine: 9, ...extra });
const call = (source, target, line = 5) => ({ source, target, line, lines: [line], count: 1, confidence: 'high', via: 'graph', test: false });

function graph(files, symbols, calls) {
  const D = { section: '/repo', files, imports: [], symbols, calls };
  computeMetrics(D);
  return D;
}

test('Type.member names a member whose symbol name is the bare member', () => {
  const D = graph(
    [file('cats/Functor.scala', 'scala'), file('cats/Other.scala', 'scala')],
    [sym('cats/Functor.scala#Functor.map', 'map'), sym('cats/Functor.scala#Functor.mapOrKeep', 'mapOrKeep'), sym('cats/Other.scala#OtherFunctor.map', 'map'), sym('cats/Other.scala#use', 'use')],
    [call('cats/Other.scala#use', 'cats/Functor.scala#Functor.map')]
  );
  for (const q of ['callers Functor.map', 'callers cats/Functor.scala#Functor.map', 'callers Functor.scala#Functor.map']) {
    const r = runQuery(D, q);
    assert.equal(r.ok, true, q);
    assert.equal(r.symbol, 'cats/Functor.scala#Functor.map');
  }
});

test('overloads of one exact name are listed as overloads', () => {
  const ids = [1, 2, 3].map(n => `J.cs#N.JsonConvert.Serialize@${n}`);
  const D = graph([file('J.cs', 'csharp')], ids.map(id => sym(id, 'Serialize')), []);
  const r = runQuery(D, 'callers JsonConvert.Serialize');
  assert.equal(r.ok, false);
  assert.match(r.error, /3 overloads/);
  assert.doesNotMatch(r.error, /contain it/);
  assert.deepEqual(r.candidates.map(c => c.id ?? c).length, 3);
});

test('a C prototype and its one definition resolve to the definition', () => {
  const D = graph(
    [file('server.c', 'c'), file('server.h', 'c'), file('main.c', 'c')],
    [sym('server.c#run', 'run', { kind: 'function' }), sym('server.h#run', 'run', { kind: 'function', endLine: undefined }), sym('main.c#main', 'main', { kind: 'function' })],
    [call('main.c#main', 'server.c#run')]
  );
  for (const q of ['callers run', 'callers server.h#run']) {
    const r = runQuery(D, q);
    assert.equal(r.ok, true, q);
    assert.equal(r.symbol, 'server.c#run');
    assert.match(r.readAs.notes[0], /prototype/);
    assert.match(formatResult(r), /^read as: /);
  }
  // Two definitions stay ambiguous; a prototype alone is not redirected.
  const two = graph([file('a.c', 'c'), file('b.c', 'c'), file('a.h', 'c')], [sym('a.c#f', 'f', { kind: 'function' }), sym('b.c#f', 'f', { kind: 'function' }), sym('a.h#f', 'f', { kind: 'function', endLine: undefined })], []);
  assert.match(runQuery(two, 'callers f').error, /ambiguous/);
});

test('search counts exact matches and says when none is exact', () => {
  const D = graph([file('a.py', 'python')], [sym('a.py#Q.filter_it', 'filter_it'), sym('a.py#Q.filter_other', 'filter_other')], []);
  const some = runQuery(D, 'search filter_it --symbols');
  assert.equal(some.stats.exact, 1);
  assert.match(some.summary, /1 exact match; best a\.py#Q\.filter_it \(exact\)/);
  const none = runQuery(D, 'search filt --symbols');
  assert.equal(none.stats.exact, 0);
  assert.match(none.summary, /no exact match; closest /);
  assert.doesNotMatch(none.summary, /; best /);
});

test('paged text prints rows like a short list, never raw row JSON', () => {
  const symbols = [sym('a.ts#target', 'target', { kind: 'function' })];
  const calls = [];
  for (let i = 0; i < 60; i++) {
    symbols.push(sym(`c${i}.ts#caller${i}`, `caller${i}`, { kind: 'function' }));
    calls.push(call(`c${i}.ts#caller${i}`, 'a.ts#target', i + 1));
  }
  const D = graph([file('a.ts', 'typescript'), ...symbols.slice(1).map(s => file(s.file, 'typescript'))], symbols, calls);
  const r = runQuery(D, 'callers target --tokens 600');
  assert.ok(r.pagination, 'paged');
  const text = formatResult(r);
  assert.doesNotMatch(text, /^\s*rows: \{/m);
  assert.match(text, /caller0 \(graph\/high\)/);
});
