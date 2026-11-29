import assert from 'node:assert/strict';
import test from 'node:test';
import { indexOf } from '../src/runtime/query-index.ts';
import { hubs } from '../src/runtime/query-hubs.ts';
import { runQuery } from '../src/runtime/query.ts';
import { reachTotals } from '../src/runtime/ranking-reach.ts';
import { csr } from '../src/graph-model.ts';

function graph(n, edges) {
  const ids = Array.from({ length: n }, (_, i) => `src/f${i}.ts`);
  return {
    section: '/ranking',
    files: ids.map((id, i) => ({ id, label: `f${i}.ts`, check: { bytes: i + 1 } })),
    symbols: ids.map(file => ({ id: `${file}#f`, file, name: 'f', kind: 'function', line: 1 })),
    imports: edges.map(([a, b]) => ({ source: ids[a], target: ids[b], resolution: ['static-import'], line: 1 })),
    calls: edges.map(([a, b]) => ({ source: `${ids[a]}#f`, target: `${ids[b]}#f`, count: 1, confidence: 'high' })),
  };
}

function reachable(n, edges, start, reverse = false) {
  const seen = new Set([start]);
  for (const u of seen)
    for (const [a, b] of edges)
      if ((reverse ? b : a) === u) seen.add(reverse ? a : b);
  return [...seen];
}

test('hubs reads each saved file size once across overlapping closures', () => {
  const n = 128;
  const D = graph(n, Array.from({ length: n - 1 }, (_, i) => [i, i + 1]));
  let reads = 0;
  for (const [i, file] of D.files.entries()) Object.defineProperty(file.check, 'bytes', { get() { reads++; return i + 1; } });
  const result = hubs(indexOf(D), { args: ['all'] });
  assert.equal(result.rows.length, n - 1);
  assert.ok(reads <= n, `saved size reads must be linear, observed ${reads} for ${n} files`);
});

test('rankings retain exact reachability across cycles, diamonds, disconnected nodes and filters', () => {
  for (const edges of [
    [[0, 1], [1, 2], [2, 0], [2, 3], [1, 3], [3, 4]],
    [[0, 1], [0, 2], [1, 3], [2, 3], [3, 4], [4, 5], [5, 4]],
    Array.from({ length: 40 }, (_, i) => [i, i + 1]),
  ]) {
    const n = Math.max(...edges.flat()) + 2;
    const D = graph(n, edges);
    for (const suffix of ['', ' --tests', ' --eager']) {
      const h = runQuery(D, `hubs all${suffix} --tokens ${Number.MAX_SAFE_INTEGER}`);
      assert.equal(h.ok, true, h.error);
      const expected = D.files.map((f, v) => {
        const reached = reachable(n, edges, v);
        const importers = edges.filter(([, to]) => to === v).length;
        const bytes = reached.reduce((sum, u) => sum + u + 1, 0);
        return { id: f.id, importers, closureFiles: reached.length, closureBytes: bytes, value: importers * bytes };
      }).filter(r => r.importers).sort((a, b) => b.value - a.value || (a.id < b.id ? -1 : 1));
      assert.deepEqual(h.rows.map(({ id, importers, closureFiles, closureBytes, value }) => ({ id, importers, closureFiles, closureBytes, value })), expected);
    }
    const c = runQuery(D, `critical functions all --tokens ${Number.MAX_SAFE_INTEGER}`);
    assert.equal(c.ok, true, c.error);
    for (const row of c.rows) {
      const v = D.files.findIndex(f => f.id === row.id);
      assert.equal(row.transitiveCallers, reachable(n, edges, v, true).length - 1);
    }
  }
});

test('shared reach totals preserve weighted unions and unknown values across word boundaries', () => {
  let seed = 47;
  const rand = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 2 ** 32);
  for (const n of [0, 1, 31, 32, 33, 65, 130]) {
    const edges = [];
    for (let u = 0; u < n; u++) for (let v = 0; v < n; v++)
      if (rand() < 3 / Math.max(n, 1)) edges.push([u, v]);
    const ids = Array.from({ length: n }, (_, i) => `${i}`);
    const G = csr(ids, edges.map(([u, v]) => ({ source: ids[u], target: ids[v], weight: 1, test: false })));
    const weights = Float64Array.from(ids, (_, i) => i % 17 === 0 ? NaN : i);
    for (const starts of [undefined, n ? [0] : []]) {
      const totals = reachTotals(G, weights, starts);
      for (const u of starts ?? ids.map(Number)) {
        const seen = reachable(n, edges, u);
        assert.equal(totals.counts[u], seen.length);
        assert.equal(totals.sums[u], seen.reduce((sum, v) => sum + weights[v], 0));
      }
    }
  }
});

test('chain reachability scans adjacency linearly instead of once for every root', () => {
  const n = 4096, ids = Array.from({ length: n }, (_, i) => `${i}`);
  const G = csr(ids, ids.slice(1).map((target, i) => ({ source: ids[i], target, weight: 1, test: false })));
  let reads = 0;
  const targets = G.out.targets;
  G.out.targets = new Proxy(targets, { get(target, key) { if (/^\d+$/.test(String(key))) reads++; return Reflect.get(target, key, target); } });
  const totals = reachTotals(G);
  for (let u = 0; u < n; u++) assert.equal(totals.counts[u], n - u);
  assert.ok(reads <= 3 * (n - 1), `adjacency reads ${reads} exceed linear bound`);
});

test('overlapping DAG blocks and sparse disconnected DAGs count each descendant once', () => {
  for (const connected of [6, 130]) {
    const n = 130, ids = Array.from({ length: n }, (_, i) => `${i}`), edges = [];
    for (let u = 0; u < connected; u++) for (const v of [u + 1, u + 2]) if (v < connected) edges.push([u, v]);
    const G = csr(ids, edges.map(([u, v]) => ({ source: ids[u], target: ids[v], weight: 1, test: false })));
    const weights = Float64Array.from(ids, (_, i) => i === 65 ? NaN : i + 1);
    const result = reachTotals(G, weights);
    for (let u = 0; u < n; u++) {
      const seen = reachable(n, edges, u);
      assert.equal(result.counts[u], seen.length);
      assert.equal(result.sums[u], seen.reduce((sum, v) => sum + weights[v], 0));
    }
  }
});
