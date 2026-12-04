import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { validateFlow } from '../src/schema.mjs';

function fanout(count) {
  return {
    version: 1,
    name: 'Scale accounting',
    agents: Array.from({ length: count }, (_, i) => ({
      id: `a${i}`,
      grants: ['localRead'],
    })),
    nodes: Array.from({ length: count }, (_, i) => [
      {
        id: `read${i}`,
        agent: `a${i}`,
        type: 'tool',
        tokens: 80,
        duration: 10,
        evidence: [`fact${i}`],
      },
      {
        id: `model${i}`,
        agent: `a${i}`,
        type: 'llm',
        output: 10,
        after: [`read${i}`],
      },
      {
        id: `verify${i}`,
        agent: `a${i}`,
        type: 'verify',
        requires: [`fact${i}`],
        after: [`model${i}`],
      },
    ]).flat(),
    policies: {
      concurrency: 1000,
      toolConcurrency: 1000,
      rpm: 100000,
      tpm: 100000000,
      budget: 100,
      maxEvents: 50000,
    },
  };
}

test('high-fan-in verification has declared report size instead of per-fact synthetic growth', () => {
  const count = 512;
  const sim = new Simulator({
    version: 1,
    name: 'High fan-in verification',
    agents: [{ id: 'lead', grants: ['localRead'] }],
    nodes: [
      ...Array.from({ length: count }, (_, index) => ({
        id: `read${index}`,
        type: 'tool',
        agent: 'lead',
        tokens: 1,
        evidence: [`fact${index}`],
        duration: 1,
      })),
      {
        id: 'verify-all',
        type: 'verify',
        agent: 'lead',
        requires: Array.from({ length: count }, (_, index) => `fact${index}`),
        after: Array.from({ length: count }, (_, index) => `read${index}`),
        reportTokens: 240,
      },
    ],
  }).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.verified.size, count);
  assert.equal(
    sim.agents.get('lead').blocks.find(block => block.kind === 'verification')
      .tokens,
    240
  );
});

test('1000 agents complete 3000 tasks with exact billing and change-only context history', () => {
  const start = performance.now();
  const sim = new Simulator(fanout(1000)).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.verified.size, 1000);
  assert.equal(sim.metrics.requests, 1000);
  assert.equal(sim.active.length, 0);
  assert.equal(sim.reserved, 0);
  assert.equal(sim.contextSampling, 'changes');
  const points = sim.contextSamples.reduce(
    (sum, s) => sum + s.values.length,
    0
  );
  assert.ok(
    points < 10000,
    `Unexpected duplicate occupancy snapshots: ${points}`
  );
  const billed = sim.events
    .filter(e => ['usage', 'service-cost'].includes(e.type))
    .reduce((n, e) => n + e.cost, 0);
  assert.ok(Math.abs(billed - sim.metrics.cost) < 1e-9);
  console.log(
    `1000 agents / 3000 tasks: ${(performance.now() - start).toFixed(1)}ms; ${sim.events.length} events; ${points} occupancy records`
  );
});

test('large change-only history preserves every final occupancy and crash/resume transitions', () => {
  const sim = new Simulator(fanout(33));
  sim.checkpoint();
  sim.step();
  sim.crash();
  assert.equal(sim.contextSamples.at(-1).values.length, 33);
  assert.ok(sim.contextSamples.at(-1).values.every(a => a.tokens === 0));
  sim.resume();
  sim.run();
  const latest = new Map(
    sim.contextSamples.flatMap(s => s.values.map(a => [a.id, a.tokens]))
  );
  for (const id of sim.agents.keys())
    assert.equal(latest.get(id), sim.occupancy(id));
});

test('validation handles a reversed 20000-node chain without recursive stack overflow and rejects its cycle', () => {
  const flow = {
    version: 1,
    name: 'Deep chain',
    agents: [{ id: 'a' }],
    nodes: Array.from({ length: 20000 }, (_, i) => ({
      id: `n${i}`,
      agent: 'a',
      type: 'wait',
      after: i < 19999 ? [`n${i + 1}`] : [],
    })),
  };
  assert.equal(validateFlow(flow).nodes.length, 20000);
  flow.nodes.at(-1).after = ['n0'];
  assert.throws(() => validateFlow(flow), /Cycle/);
});

test('critical-path priority reduces makespan on a resource-constrained DAG without changing work', () => {
  const flow = {
    version: 1,
    name: 'Scheduling',
    agents: [{ id: 'a' }, { id: 'b' }, { id: 'c' }],
    policies: { toolConcurrency: 1 },
    nodes: [
      { id: 'short', agent: 'a', type: 'tool', tokens: 10, duration: 10 },
      { id: 'long', agent: 'b', type: 'tool', tokens: 10, duration: 100 },
      { id: 'tail', agent: 'c', type: 'wait', duration: 100, after: ['long'] },
    ],
  };
  const fifo = new Simulator(flow).run();
  const critical = new Simulator({
    ...flow,
    policies: { ...flow.policies, scheduler: 'criticalPath' },
  }).run();
  assert.equal(fifo.status, 'complete');
  assert.equal(critical.status, 'complete');
  assert.ok(critical.time < fifo.time);
  assert.equal(critical.metrics.cost, fifo.metrics.cost);
});

test('a failed dependency propagates through 20000 reverse-declared tasks without repeated scans', () => {
  const sim = new Simulator({
    version: 1,
    name: 'Failure cascade',
    agents: [{ id: 'a' }],
    nodes: Array.from({ length: 20000 }, (_, i) => ({
      id: `n${i}`,
      agent: 'a',
      type: 'wait',
      after: i < 19999 ? [`n${i + 1}`] : [],
    })),
  });
  sim.tasks.get('n19999').status = 'blocked';
  sim.propagate();
  assert.equal(
    [...sim.tasks.values()].filter(t => t.status === 'skipped').length,
    19999
  );
});

test('critical-path scheduling keeps arrived user steering before model preparation', () => {
  const sim = new Simulator({
    version: 1,
    name: 'Steering priority',
    agents: [{ id: 'a' }],
    policies: { scheduler: 'criticalPath' },
    nodes: [
      { id: 'model', agent: 'a', type: 'llm', output: 10 },
      { id: 'user', agent: 'a', type: 'user', tokens: 123 },
    ],
  }).run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.spans.find(s => s.kind === 'llm').input, 1623);
});

function poolPair(extra = {}) {
  return {
    version: 1,
    name: 'Runtime pool',
    agents: [{ id: 'a' }, { id: 'b' }],
    nodes: [
      {
        id: 'model',
        agent: 'a',
        agentPool: ['a', 'b'],
        poolRelease: 'read',
        type: 'llm',
        output: 10,
      },
      {
        id: 'read',
        agent: 'a',
        agentFrom: 'model',
        type: 'tool',
        tokens: 10,
        evidence: ['fact'],
        after: ['model'],
      },
    ],
    ...extra,
  };
}

test('pool tools enforce the selected worker authority rather than their placeholder agent', () => {
  const flow = poolPair();
  flow.agents[1].grants = [];
  flow.nodes.unshift({ id: 'busy', agent: 'a', type: 'wait', duration: 10000 });
  const sim = new Simulator(flow).run();
  assert.equal(sim.tasks.get('model').agent, 'b');
  assert.equal(sim.tasks.get('read').agent, 'b');
  assert.equal(sim.tasks.get('read').status, 'blocked');
  assert.equal(sim.metrics.tools, 0);
  assert.equal(sim.poolLeases.size, 0);
});

test('checkpoint recovery restores pool assignment and releases ownership only after its tool', () => {
  const flow = poolPair();
  const baseline = new Simulator(flow).run();
  const sim = new Simulator(flow);
  sim.step();
  assert.equal(sim.tasks.get('model').status, 'done');
  assert.equal(sim.tasks.get('read').status, 'pending');
  assert.equal(sim.poolLeases.size, 1);
  assert.equal(sim.checkpoint(), true);
  sim.crash();
  assert.equal(sim.poolLeases.size, 0);
  assert.equal(sim.resume(), true);
  assert.equal(sim.poolLeases.size, 1);
  sim.run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.poolLeases.size, 0);
  assert.equal(sim.metrics.cost, baseline.metrics.cost);
  assert.equal(sim.metrics.requests, baseline.metrics.requests);
  assert.equal(sim.tasks.get('read').agent, sim.tasks.get('model').agent);
});

test('pool validation rejects incompatible candidate reserves and malformed assignment boundaries', () => {
  const flow = poolPair();
  flow.agents[1].reserve = 5;
  assert.throws(() => validateFlow(flow), /exceeds agent reserve for b/);
  const missing = poolPair();
  missing.nodes[1].agentFrom = 'other';
  assert.throws(() => validateFlow(missing), /poolRelease/);
  const noDependency = poolPair();
  noDependency.nodes[1].after = [];
  assert.throws(() => validateFlow(noDependency), /poolRelease/);
});

test('resume preserves the live pool lease when completed pairs were declared later', () => {
  const pair = (id, at, releaseAt) => [
    {
      id,
      agent: 'a',
      type: 'llm',
      agentPool: ['a'],
      poolRelease: `${id}tool`,
      output: 1,
      at,
    },
    {
      id: `${id}tool`,
      agent: 'a',
      type: 'tool',
      agentFrom: id,
      after: [id],
      at: releaseAt,
      duration: 1,
      tokens: 10,
    },
  ];
  const sim = new Simulator({
    version: 1,
    name: 'Out-of-order leases',
    agents: [{ id: 'a' }],
    policies: { requestLatency: 0, outputPerSecond: 1000 },
    nodes: [
      ...pair('later', 200, 300),
      ...pair('earlier', 0, 100),
      ...pair('next', 250, 350),
    ],
  });
  while (sim.time < 201 && sim.status === 'ready') sim.step();
  assert.equal(sim.poolLeases.get('a'), 'later');
  assert.equal(sim.checkpoint(), true);
  sim.crash();
  sim.resume();
  assert.equal(sim.poolLeases.get('a'), 'later');
  sim.run();
  assert.equal(sim.status, 'complete');
  const assigned = sim.events.find(
    e => e.type === 'pool-assignment' && e.task === 'next'
  );
  assert.ok(assigned.time >= 301);
  assert.equal(sim.poolLeases.size, 0);
});
