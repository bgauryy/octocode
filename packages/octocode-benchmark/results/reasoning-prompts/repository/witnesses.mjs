// Positive controls for the fault bank. These never go to benchmark participants.
import assert from 'node:assert/strict';
import { compareRuns, markStale, dedupe } from './ledger.mjs';
import { analyzePlan, loadPlan } from './dep-graph.mjs';
import { checkLogic } from './check-model.mjs';
const run = (metrics, evidence = [], acceptancePassed = true) => ({
  metrics,
  evidence,
  acceptancePassed,
});
const metric = (a, b) => compareRuns(run({ x: a }), run({ x: b })).metrics[0];
assert.equal(metric([0, 2], [2, 4]).verdict, 'within-spread');
assert.equal(metric([0, 4], 3).verdict, 'within-spread');
assert.equal(metric([1, 5], 2).before.median, 3);
assert.equal(metric(0, 1).relativePercent, null);
assert.equal(metric(-4, -2).relativePercent, 50);
assert.deepEqual(compareRuns(run({}), run({ x: 2 })).unpaired, ['x']);
assert.deepEqual(compareRuns(run({}, ['a', 'a']), run({})).lostEvidence, ['a']);
assert.equal(compareRuns(run({}), run({}, [], false)).ok, false);
assert.throws(() =>
  compareRuns({ metrics: {}, acceptancePassed: true }, run({}))
);
assert.throws(() => metric(Infinity, 1));

const plan = (tasks, changed = [], available = []) =>
  analyzePlan(loadPlan({ tasks, available }), changed);
const a = {
  id: 'A',
  output: 'x',
  status: 'accepted',
  owner: 'one',
  scope: 'dir',
};
const b = { id: 'B', inputs: 'x', output: 'y', owner: 'two', scope: 'dir' };
const c = { id: 'C', inputs: 'y', status: 'accepted' };
assert.deepEqual(plan([{ ...a, status: 'reported' }, b]).ready, []);
assert.deepEqual(
  plan([{ ...a, inputs: 'seed' }, b], ['seed'], ['seed']).ready,
  []
);
assert.deepEqual(
  plan([a, b, c], ['A']).stale.map(r => r.id),
  ['C']
);
assert.deepEqual(
  plan([{ ...a, status: 'failed' }, b, { ...c, status: 'pending' }]).failed[0]
    .blocks,
  ['B', 'C']
);
assert.equal(
  plan([a, { ...b, owner: 'one', inputs: [] }]).writerConflicts.length,
  0
);
assert.equal(plan([a, b]).writerConflicts.length, 0);
assert.deepEqual(plan([b], [], ['x']).ready, ['B']);
assert.deepEqual(plan([{ ...b, status: 'blocked', inputs: [] }]).ready, []);
assert.equal(
  plan([{ ...a, status: 'cancelled' }, b]).neverReady[0].cause,
  'cancelled-producer'
);

const logic = (claim, ...premises) => checkLogic({ premises, claim });
assert.equal(logic(['implies', 'a', 'b'], 'a').entailed, false);
assert.equal(logic(['iff', 'a', 'b'], 'b').entailed, false);
assert.equal(logic('b', 'a', 'b').entailed, true);
assert.equal(
  logic(['implies', 'a', 'b'], ['not', 'a']).antecedentReachable,
  false
);
assert.equal(logic('a', 'b', ['not', 'b']).entailed, null);
assert.equal(logic(['and', 'a', ['not', 'a']]).contradiction, true);
assert.deepEqual(logic('a').counterexample, { a: false });
assert.equal(logic('x', ...Array(127).fill('x')).entailed, true);
assert.equal(
  logic('x0', ...Array.from({ length: 12 }, (_, i) => 'x' + i)).valuations,
  4096
);
assert.throws(() => logic(['not', 'a', 'b']));

const row = (name, dependsOn = [], state = 'verified') => ({
  name,
  dependsOn,
  state,
  rawState: state,
  line: 1,
  check: 'ok',
  evidence: '',
  source: { extra: false },
});
assert.equal(markStale([row('r', ['src*'])], ['src1']).length, 1);
assert.equal(markStale([row('src1')], ['src*']).length, 1);
assert.equal(
  markStale(
    [
      row('a'),
      row('b', ['a']),
      row('c', ['b'], 'failed'),
      row('d', ['b'], 'queued'),
    ],
    ['a']
  ).length,
  3
);
const queued = () => row('x', [], 'queued');
for (const extra of [
  { source: { extra: true } },
  { evidence: 'proof' },
  { dependsOn: ['other'] },
  { check: 'different' },
]) {
  assert.equal(dedupe([row('x'), { ...queued(), ...extra }])[0].kept.length, 2);
}
assert.equal(dedupe([queued(), row('x')])[0].kept.length, 1);
assert.deepEqual(markStale([row('b', ['a'])], ['a'])[0].via, ['a', 'b']);
