import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  orchestrationFlow,
  compareOrchestrations,
  sweepOrchestrations,
  strategyNames,
} from '../src/orchestration.mjs';
import { Simulator } from '../src/engine.mjs';

const strategies = Object.keys(strategyNames);
const itemWork = flow =>
  flow.nodes
    .filter(node => node.id.startsWith('item-'))
    .map(node => ({
      id: node.id,
      type: node.type,
      tokens: node.tokens,
      output: node.output,
      evidence: node.evidence,
      duration: node.duration,
    }));
for (const workItems of [1, 6, 24])
  test(`all strategies preserve ${workItems} work items and identical evidence obligations`, () => {
    const flows = strategies.map(strategy =>
      orchestrationFlow(strategy, { workItems, workers: 8, toolTokens: 1800 })
    );
    const baseline = flows[0];
    for (const flow of flows) {
      assert.deepEqual(itemWork(flow), itemWork(baseline));
      assert.deepEqual(
        flow.nodes.find(node => node.type === 'verify').requires,
        baseline.nodes.find(node => node.type === 'verify').requires
      );
      assert.equal(
        flow.nodes.filter(node => node.type === 'tool').length,
        workItems
      );
      assert.equal(
        flow.nodes.find(node => node.id === 'synthesize').output,
        baseline.nodes.find(node => node.id === 'synthesize').output
      );
    }
  });
test('all default strategies complete exactly the same required facts', () => {
  const rows = compareOrchestrations();
  assert.equal(rows.length, strategies.length);
  assert.ok(rows.every(row => row.eligible && row.status === 'complete'));
  for (const row of rows) assert.deepEqual(row.verified, rows[0].verified);
  assert.ok(rows.some(row => row.frontier));
  assert.ok(
    rows.every(
      row =>
        Number.isFinite(row.cost) &&
        Number.isFinite(row.time) &&
        Number.isFinite(row.reasoning)
    )
  );
});
test('coordination overhead is explicit and separate verifier owns the primary check', () => {
  const single = orchestrationFlow('single'),
    hub = orchestrationFlow('hub'),
    swarm = orchestrationFlow('swarm'),
    verifier = orchestrationFlow('verifier');
  assert.equal(single.agents.length, 1);
  assert.equal(single.nodes.filter(node => node.type === 'message').length, 0);
  assert.ok(hub.nodes.some(node => node.id === 'coordinate'));
  assert.ok(swarm.nodes.filter(node => node.id.startsWith('peer-')).length > 0);
  assert.equal(
    verifier.nodes.find(node => node.type === 'verify').agent,
    'verifier'
  );
  assert.ok(
    verifier.nodes
      .filter(node => node.type === 'tool')
      .every(node => node.agent !== 'verifier')
  );
});
test('blocked cheap runs never enter the frontier', () => {
  const rows = compareOrchestrations({ policies: { artifactCap: 1 } });
  assert.ok(
    rows.every(
      row => row.status === 'blocked' && !row.eligible && !row.frontier
    )
  );
});
test('generation and comparison preserve caller inputs and apply profile overrides', () => {
  const options = {
    workItems: 4,
    workers: 2,
    toolTokens: 1500,
    policies: { cache: 'shared' },
    agentOverrides: { window: 20000, reserve: 800 },
    workerProfile: { prefix: 800, reserve: 700 },
  };
  const before = structuredClone(options);
  const rows = compareOrchestrations(options);
  assert.deepEqual(options, before);
  for (const row of rows) {
    assert.ok(row.flow.agents.every(agent => agent.window === 20000));
    for (const node of row.flow.nodes.filter(item => item.type === 'llm'))
      assert.ok(
        node.output <=
          row.flow.agents.find(agent => agent.id === node.agent).reserve
      );
  }
  assert.deepEqual(itemWork(rows[0].flow), itemWork(rows[1].flow));
});
test('invalid algorithm or unbounded workload settings reject at the boundary', () => {
  assert.throws(() => orchestrationFlow('magic'), /Unknown orchestration/);
  for (const options of [
    { workItems: 0 },
    { workItems: 1001 },
    { workers: 1001 },
    { workers: 1.5 },
    { toolTokens: 0 },
    { agentOverrides: [] },
  ])
    assert.throws(() => orchestrationFlow('hub', options));
});
test('changing worker count redistributes fixed items rather than generating extra work', () => {
  const one = orchestrationFlow('hub', { workers: 1 }),
    eight = orchestrationFlow('hub', { workers: 8 });
  assert.deepEqual(itemWork(one), itemWork(eight));
  assert.equal(
    new Simulator(one).run().verified.size,
    new Simulator(eight).run().verified.size
  );
});

test('profiles cannot silently shrink the fixed declared workload to fit', () => {
  for (const strategy of strategies)
    assert.throws(
      () => orchestrationFlow(strategy, { agentOverrides: { reserve: 200 } }),
      /output|reserve/i
    );
  const flow = orchestrationFlow('single', {
    agentOverrides: { reserve: 600 },
  });
  assert.equal(flow.nodes.find(node => node.id === 'synthesize').output, 500);
  assert.ok(
    flow.nodes
      .filter(node => node.id.startsWith('item-model-'))
      .every(node => node.output === 250)
  );
});

test('hierarchy has explicit leader planning, aggregation and evidence-preserving reports', () => {
  const flow = orchestrationFlow('hierarchy', {
    workItems: 12,
    workers: 6,
    teamSize: 2,
  });
  assert.equal(flow.agents.length, 10);
  assert.equal(flow.nodes.filter(n => n.id.startsWith('team-plan-')).length, 3);
  assert.equal(
    flow.nodes.filter(n => n.id.startsWith('team-merge-')).length,
    3
  );
  for (const n of flow.nodes.filter(item => item.id.startsWith('return-')))
    assert.match(n.to, /^team/);
  const sim = new Simulator(flow).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.verified.size, 12);
});

test('uneven work and injected failures stay identical across all strategies', () => {
  const options = {
    workItems: 6,
    itemDurations: [2000, 1, 800, 30, 60, 90],
    itemFailures: [0, 1, 0, 0, 0, 0],
  };
  const rows = compareOrchestrations(options);
  assert.ok(rows.every(row => row.eligible));
  for (const row of rows) {
    assert.deepEqual(itemWork(row.flow), itemWork(rows[0].flow));
    assert.equal(row.retries, 1);
  }
});

test('static least-loaded assignment distributes uneven durations without inventing work', () => {
  const options = {
    workers: 2,
    workItems: 4,
    itemDurations: [5000, 100, 100, 100],
  };
  const rr = orchestrationFlow('hub', options);
  const balanced = orchestrationFlow('hub', {
    ...options,
    assignment: 'leastLoaded',
  });
  assert.deepEqual(itemWork(rr), itemWork(balanced));
  assert.equal(
    balanced.nodes.find(n => n.id === 'item-read-2').agent,
    'worker1'
  );
  assert.equal(rr.nodes.find(n => n.id === 'item-read-2').agent, 'worker0');
});

test('dispatch window and pipeline add ordering without reducing evidence workload', () => {
  const flow = orchestrationFlow('hub', { batchSize: 1 });
  const pipeline = orchestrationFlow('pipeline');
  for (let i = 1; i < 6; i++) {
    assert.ok(
      flow.nodes
        .find(n => n.id === `item-model-${i}`)
        .after.includes(`item-read-${i - 1}`)
    );
    assert.ok(
      pipeline.nodes
        .find(n => n.id === `item-model-${i}`)
        .after.includes(`stage-transfer-${i}`)
    );
    assert.ok(
      pipeline.nodes
        .find(n => n.id === `stage-transfer-${i}`)
        .after.includes(`item-read-${i - 1}`)
    );
  }
  assert.deepEqual(itemWork(flow), itemWork(pipeline));
  assert.equal(new Simulator(flow).run().verified.size, 6);
});

test('configuration sweep compares equal work and excludes blocked candidates', () => {
  const rows = sweepOrchestrations({
    base: { workItems: 6 },
    workerCounts: [1, 3],
    teamSizes: [1, 3],
    strategies: ['single', 'hub', 'hierarchy'],
  });
  assert.equal(rows.length, 7);
  assert.ok(rows.every(row => row.eligible));
  assert.ok(rows.some(row => row.frontier));
  for (const row of rows) assert.deepEqual(row.verified, rows[0].verified);
  assert.throws(
    () =>
      sweepOrchestrations({
        workerCounts: Array(101).fill(1),
        strategies: ['hub'],
      }),
    /100 configurations/
  );
});

test('workload vectors, scheduling options and strategy selections validate before simulation', () => {
  for (const options of [
    { itemDurations: [1] },
    { itemFailures: Array(6).fill(11) },
    { assignment: 'magic' },
    { teamSize: 0 },
    { batchSize: 0 },
  ])
    assert.throws(() => orchestrationFlow('hub', options));
  for (const candidateStrategies of [[], ['hub', 'hub'], ['magic']])
    assert.throws(() =>
      compareOrchestrations({ strategies: candidateStrategies })
    );
});

test('separate verifier pays for a model review before symbolic evidence checking', () => {
  const flow = orchestrationFlow('verifier');
  const review = flow.nodes.find(n => n.id === 'verifier-review');
  assert.equal(review.type, 'llm');
  assert.equal(review.agent, 'verifier');
  assert.deepEqual(flow.nodes.find(n => n.id === 'verify').after, [
    'verifier-review',
  ]);
  const sim = new Simulator(flow).run();
  assert.equal(sim.status, 'complete');
  assert.ok(sim.metrics.requests > 6);
});

test('1000 workers preserve all evidence through flat and team-leader orchestration', () => {
  const rows = compareOrchestrations({
    strategies: ['hub', 'hierarchy'],
    workItems: 1000,
    workers: 1000,
    teamSize: 20,
    policies: {
      concurrency: 1000,
      toolConcurrency: 1000,
      rpm: 100000,
      tpm: 100000000,
      budget: 1000,
      maxEvents: 50000,
      maxTime: 3600000,
    },
    agentOverrides: { window: 1000000, reserve: 1000 },
  });
  for (const row of rows) {
    assert.equal(row.status, 'complete');
    assert.equal(row.verified.length, 1000);
    assert.ok(row.eligible);
    assert.ok(Number.isFinite(row.cost));
  }
  assert.equal(rows[0].agents, 1001);
  assert.equal(rows[1].agents, 1051);
  assert.deepEqual(itemWork(rows[0].flow), itemWork(rows[1].flow));
});

test('online pool binds the next item to the worker that actually finishes first', () => {
  const flow = orchestrationFlow('pool', {
    workItems: 4,
    workers: 2,
    itemDurations: [20000, 10, 10, 10],
    policies: {
      concurrency: 2,
      toolConcurrency: 2,
      dispatcher: 'firstAvailable',
    },
  });
  for (const node of flow.nodes.filter(n => n.id.startsWith('item-model-')))
    assert.equal(node.agentPool.length, 2);
  const sim = new Simulator(flow).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.verified.size, 4);
  assert.equal(sim.tasks.get('item-model-0').agent, 'worker0');
  assert.equal(sim.tasks.get('item-model-1').agent, 'worker1');
  assert.equal(sim.tasks.get('item-model-2').agent, 'worker1');
  assert.equal(sim.tasks.get('item-read-2').agent, 'worker1');
  assert.equal(sim.tasks.get('item-model-3').agent, 'worker1');
  const rr = new Simulator(
    orchestrationFlow('hub', {
      workItems: 4,
      workers: 2,
      itemDurations: [20000, 10, 10, 10],
      policies: { concurrency: 2, toolConcurrency: 2 },
    })
  ).run();
  assert.ok(sim.time < rr.time);
});

test('pool dispatcher preserves the same work with retries and least-context selection', () => {
  const options = {
    workItems: 8,
    workers: 3,
    itemFailures: [1, 0, 0, 1, 0, 0, 0, 0],
    policies: { dispatcher: 'leastContext' },
  };
  const pool = orchestrationFlow('pool', options);
  const hub = orchestrationFlow('hub', options);
  assert.deepEqual(itemWork(pool), itemWork(hub));
  const sim = new Simulator(pool).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.verified.size, 8);
  assert.equal(sim.metrics.retries, 2);
  for (let i = 0; i < 8; i++)
    assert.equal(
      sim.tasks.get(`item-model-${i}`).agent,
      sim.tasks.get(`item-read-${i}`).agent
    );
});
