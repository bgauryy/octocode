import { test } from 'node:test';
import assert from 'node:assert/strict';
import { workflowCatalog, workflow } from '../src/workflow-catalog.mjs';
import { Simulator } from '../src/engine.mjs';

const expected = [
  'bounded',
  'traversal',
  'runtime',
  'evidence-lanes',
  'write-lanes',
  'acceptance',
  'hypothesis',
  'stateful',
  'release',
  'resource',
];
test('catalog covers every execution-pattern row with an explicit limitation', () => {
  assert.deepEqual(
    workflowCatalog.map(item => item.id),
    expected
  );
  for (const entry of workflowCatalog) {
    assert.ok(['modeled', 'partial', 'unmodeled'].includes(entry.coverage));
    assert.ok(entry.limitation.length > 40);
    assert.match(entry.source, /skills\/octocode-workflows\/references\//);
  }
});
for (const id of expected)
  test(`workflow ${id} finishes its declared evidence obligations`, () => {
    const flow = workflow(id),
      run = new Simulator(flow).run();
    const obligations = flow.nodes.flatMap(node => node.requires);
    assert.ok(obligations.length > 0);
    assert.equal(run.status, 'complete');
    assert.ok(obligations.every(fact => run.verified.has(fact)));
    assert.equal(run.active.length, 0);
    assert.equal(run.reserved, 0);
  });
test('single-actor traversal never introduces worker fan-out', () => {
  const flow = workflow('traversal');
  assert.equal(flow.agents.length, 1);
  assert.ok(flow.nodes.every(node => node.agent === 'auditor'));
});
test('independent acceptance receives primary locators in a different context', () => {
  const flow = workflow('acceptance');
  const producer = flow.nodes.find(node => node.type === 'tool');
  const checker = flow.nodes.find(node => node.type === 'verify');
  assert.notEqual(producer.agent, checker.agent);
  assert.ok(
    flow.nodes.some(
      node =>
        node.type === 'message' &&
        node.agent === producer.agent &&
        node.to === checker.agent
    )
  );
});
test('release and parallel writes keep the acceptance join after all required effects', () => {
  const release = workflow('release');
  assert.deepEqual(
    release.nodes.find(node => node.id === 'publish-target').after,
    ['publish-dependency']
  );
  const lanes = workflow('write-lanes');
  assert.deepEqual(lanes.nodes.find(node => node.id === 'integrate').after, [
    'return-a',
    'return-b',
  ]);
  assert.equal(
    workflowCatalog.find(item => item.id === 'release').coverage,
    'partial'
  );
  assert.equal(
    workflowCatalog.find(item => item.id === 'write-lanes').coverage,
    'partial'
  );
});
test('workflow lookup rejects unknown names and returns fresh graphs', () => {
  assert.throws(() => workflow('unknown'), /Unknown workflow/);
  const first = workflow('bounded');
  first.nodes[0].tokens = 999;
  assert.notEqual(workflow('bounded').nodes[0].tokens, 999);
});

test('every catalog acceptance gate rejects unrecoverable primary artifacts', () => {
  for (const item of workflowCatalog) {
    const flow = workflow(item.id);
    const run = new Simulator({
      ...flow,
      policies: { ...flow.policies, artifactCap: 1 },
    }).run();
    assert.equal(run.status, 'blocked', item.id);
    assert.ok(
      run.findings.some(finding => finding.code === 'unverified-evidence'),
      item.id
    );
  }
});
