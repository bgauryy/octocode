// One native snapshot over a Cargo [workspace]: package coupling is measured per member crate (export partition),
// not collapsed into the single snapshot chunk.
import assert from 'node:assert/strict';
import test from 'node:test';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { planChunks } from '../src/runtime/plan.ts';

const file = (id) => ({ id, label: id.split('/').pop(), chunk: 'root', language: 'rust' });
const imp = (source, target) => ({ source, target, line: 1, lines: [1], confidence: 'high', test: false, count: 1, resolution: [] });
const listing = [
  'Cargo.toml',
  'crates/a/Cargo.toml', 'crates/a/src/lib.rs', 'crates/a/src/util.rs',
  'crates/b/Cargo.toml', 'crates/b/src/lib.rs',
  'crates/c/Cargo.toml', 'crates/c/src/lib.rs',
  'build.rs',
];

test('member crates of a Cargo workspace are planned as partitions and measured as packages', () => {
  const partitions = planChunks(listing, { extensions: new Set(['rs']) });
  assert.deepEqual(partitions.map((p) => p.path).toSorted(), ['.', 'crates/a', 'crates/b', 'crates/c']);
  const D = {
    section: '/repo',
    files: ['crates/a/src/lib.rs', 'crates/a/src/util.rs', 'crates/b/src/lib.rs', 'crates/c/src/lib.rs', 'build.rs'].map(file),
    // b and c depend on a; a depends on nothing outside itself.
    imports: [
      imp('crates/a/src/lib.rs', 'crates/a/src/util.rs'),
      imp('crates/b/src/lib.rs', 'crates/a/src/lib.rs'),
      imp('crates/c/src/lib.rs', 'crates/a/src/util.rs'),
    ],
    symbols: [],
    calls: [],
    exportPartitions: partitions.map(({ id, path, files, exclude }) => ({ id, path, files, ...(exclude && { exclude }) })),
  };
  computeMetrics(D);
  const by = new Map(D.exportPartitions.map((p) => [p.path, p.id]));
  const pkg = (path) => D.metrics.packages.find((p) => p.chunk === by.get(path));
  assert.deepEqual([pkg('crates/a').ca, pkg('crates/a').ce, pkg('crates/a').instability], [2, 0, 0]);
  assert.deepEqual([pkg('crates/b').ca, pkg('crates/b').ce, pkg('crates/b').instability], [0, 1, 1]);
  assert.deepEqual([pkg('crates/c').ca, pkg('crates/c').ce, pkg('crates/c').instability], [0, 1, 1]);
  assert.ok(!D.metrics.packages.some((p) => p.chunk === 'root' && p.files > 1), 'no single collapsed package');
});

test('a single-package repo keeps its one chunk as the package', () => {
  const D = { section: '/repo', files: [file('src/a.rs'), file('src/b.rs')], imports: [imp('src/a.rs', 'src/b.rs')], symbols: [], calls: [] };
  computeMetrics(D);
  assert.deepEqual(D.metrics.packages.map((p) => [p.chunk, p.files, p.ca, p.ce]), [['root', 2, 0, 0]]);
});
