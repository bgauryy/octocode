import { test } from 'node:test';
import assert from 'node:assert/strict';
import { runCampaign } from '../src/research.mjs';
const small = {
  workloads: [{ id: 'one', options: { workItems: 2 } }],
  candidates: [
    { id: 'hub', strategy: 'hub' },
    { id: 'single', strategy: 'single' },
  ],
};
test('campaign preserves identical obligations and separates frontiers by workload', () => {
  const spec = structuredClone(small);
  spec.workloads.push({ id: 'two', options: { workItems: 4 } });
  const before = structuredClone(spec);
  const report = runCampaign(spec);
  assert.deepEqual(spec, before);
  assert.deepEqual(report, runCampaign(spec));
  assert.equal(report.runs.length, 4);
  assert.ok(report.summary.every(row => row.robust && row.completed === 2));
  for (const id of ['one', 'two']) {
    const rows = report.runs.filter(r => r.workload === id);
    assert.ok(rows.some(r => r.frontier));
    assert.ok(rows.every(r => r.verifiedCount === (id === 'one' ? 2 : 4)));
  }
});
test('failed cheap candidate never wins and failure is retained in robustness totals', () => {
  const spec = structuredClone(small);
  spec.candidates[0].options = { policies: { budget: 0 } };
  const report = runCampaign(spec);
  assert.equal(report.runs[0].frontier, false);
  assert.equal(report.summary[0].robust, false);
  assert.equal(report.summary[0].completed, 0);
  assert.equal(report.summary[1].robust, true);
  assert.ok(report.runs[0].findings.some(f => f.code === 'budget'));
});
test('campaign refuses candidate workload changes and ambiguous or excessive specifications', () => {
  for (const key of [
    'workItems',
    'toolTokens',
    'itemDurations',
    'itemFailures',
  ]) {
    const spec = structuredClone(small);
    spec.candidates[0].options = { [key]: 1 };
    assert.throws(() => runCampaign(spec), /cannot change workload/);
  }
  assert.throws(() => runCampaign({ workloads: [] }), /1–32/);
  assert.throws(
    () =>
      runCampaign({
        ...small,
        candidates: [small.candidates[0], small.candidates[0]],
      }),
    /unique/
  );
  assert.throws(
    () =>
      runCampaign({
        workloads: Array.from({ length: 32 }, (_, i) => ({ id: `w${i}` })),
      }),
    /128 runs/
  );
});

test('completed postpaid overspend is ineligible rather than a budget-respecting winner', () => {
  const report = runCampaign({
    workloads: [{ id: 'one', options: { workItems: 1 } }],
    candidates: [
      {
        id: 'overspend',
        strategy: 'single',
        options: { policies: { budgetMode: 'postpaid', budget: 0.01 } },
      },
    ],
  });
  assert.equal(report.runs[0].status, 'complete');
  assert.ok(report.runs[0].cost > 0.01);
  assert.equal(report.runs[0].eligible, false);
  assert.equal(report.runs[0].frontier, false);
  assert.equal(report.summary[0].robust, false);
});
