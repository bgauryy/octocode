import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { scenario } from '../src/scenarios.mjs';
import { cacheLayers } from '../src/cache-layers.mjs';

const flow = (name, agents, nodes, policies = {}) => ({
  version: 1,
  name,
  agents,
  nodes,
  policies,
});
const request = (id, agent, after = []) => ({ id, agent, type: 'llm', after });
const metrics = sim => ({
  status: sim.status,
  ms: sim.time,
  input: sim.metrics.input,
  cached: sim.metrics.cached,
  cost: Number(sim.metrics.cost.toFixed(8)),
  verified: sim.verified.size,
});

const prefix = [];
for (const prefixLayout of ['toolsFirst', 'systemFirst']) {
  for (const operation of ['system', 'tools', 'prefix', 'evict']) {
    const sim = new Simulator(
      flow(
        'Prefix boundary',
        [{ id: 'a', prefixLayout, prefix: 1000, tools: 800 }],
        [
          request('cold', 'a'),
          { id: 'edit', type: 'cache', operation, agent: 'a', after: ['cold'] },
          request('warm', 'a', ['edit']),
        ]
      )
    ).run();
    const [cold, warm] = sim.spans.filter(span => span.kind === 'llm');
    const expected =
      operation === 'system' && prefixLayout === 'toolsFirst'
        ? 800
        : operation === 'tools' && prefixLayout === 'systemFirst'
          ? 1000
          : 0;
    assert.equal(warm.hit, expected);
    assert.equal(warm.input, cold.input + cold.output);
    assert.equal(
      sim.agents.get('a').blocks.filter(block => block.pinned).length,
      2
    );
    prefix.push({
      prefixLayout,
      operation,
      preserved: warm.hit,
      ...metrics(sim),
    });
  }
}

const scope = [];
for (const variant of [
  {},
  { scope: 'other' },
  { model: 'other' },
  { effort: 'high' },
  { toolKey: 'schema-2' },
]) {
  const sim = new Simulator(
    flow(
      'Prefix isolation',
      [
        { id: 'a', prefixLayout: 'toolsFirst', tools: 800 },
        { id: 'b', prefixLayout: 'toolsFirst', tools: 800, ...variant },
      ],
      [request('one', 'a'), request('two', 'b', ['one'])],
      { cache: 'shared' }
    )
  ).run();
  const hit = sim.spans.find(span => span.task === 'two').hit;
  assert.equal(hit, Object.keys(variant).length ? 0 : 1800);
  scope.push({ variant, hit });
}

const fanout = [
  { name: 'cold', cache: 'off' },
  { name: 'shared', cache: 'shared' },
  { name: 'completion barrier', cache: 'shared', warmBarrier: true },
  {
    name: 'first token barrier',
    cache: 'shared',
    warmBarrier: true,
    cacheAvailable: 'firstToken',
  },
].map(({ name, ...patch }) => {
  const graph = scenario('stampede');
  const sim = new Simulator({
    ...graph,
    policies: { ...graph.policies, ...patch },
  }).run();
  assert.equal(sim.status, 'complete');
  return { name, ...metrics(sim) };
});
assert.equal(new Set(fanout.map(row => row.verified)).size, 1);

const affinity = ['fifo', 'cacheAffinity'].map(scheduler => {
  const sim = new Simulator(
    flow(
      'Reusable prefix before TTL',
      [
        { id: 'seed', prefixLayout: 'toolsFirst' },
        { id: 'cold', prefixLayout: 'toolsFirst', toolKey: 'different-schema' },
        { id: 'reuse', prefixLayout: 'toolsFirst' },
      ],
      [
        request('seed', 'seed'),
        request('cold', 'cold', ['seed']),
        request('reuse', 'reuse', ['seed']),
      ],
      { scheduler, cache: 'shared', concurrency: 1, cacheTtl: 1000 }
    )
  ).run();
  return {
    scheduler,
    order: sim.spans.map(span => span.task),
    ...metrics(sim),
  };
});
assert.equal(affinity[0].cached, 0);
assert.equal(affinity[1].cached, 1500);

const context = [
  { name: 'raw', offload: false, compact: 'off' },
  { name: 'offload', offload: true, compact: 'off' },
  { name: 'mask', offload: false, compact: 'mask' },
  { name: 'summary', offload: false, compact: 'summary', keepTail: 0 },
  { name: 'truncated offload', offload: true, compact: 'off', artifactCap: 20 },
].map(({ name, ...policy }) => {
  const sim = new Simulator(
    flow(
      'Context pressure',
      [{ id: 'a', window: 5000, prefixLayout: 'toolsFirst' }],
      [
        {
          id: 'read',
          agent: 'a',
          type: 'tool',
          tokens: 3700,
          evidence: ['middle'],
        },
        request('answer', 'a', ['read']),
        {
          id: 'verify',
          agent: 'a',
          type: 'verify',
          after: ['answer'],
          requires: ['middle'],
        },
      ],
      policy
    )
  ).run();
  return {
    name,
    ...metrics(sim),
    findings: sim.findings.map(f => f.code),
    blocks: sim.agents
      .get('a')
      .blocks.map(({ kind, tokens }) => ({ kind, tokens })),
  };
});
assert.equal(context.find(row => row.name === 'raw').status, 'blocked');
assert.equal(context.find(row => row.name === 'offload').verified, 1);
assert.equal(context.find(row => row.name === 'truncated offload').verified, 0);

const earlyCompaction = ['off', 'mask', 'summary'].map(compact => {
  const sim = new Simulator(
    flow(
      'Earlier compaction',
      [{ id: 'a', window: 5000 }],
      [
        {
          id: 'read',
          agent: 'a',
          type: 'tool',
          tokens: 2700,
          evidence: ['middle'],
        },
        request('answer', 'a', ['read']),
        {
          id: 'verify',
          agent: 'a',
          type: 'verify',
          after: ['answer'],
          requires: ['middle'],
        },
      ],
      { offload: false, compact, keepTail: 0, threshold: 0.8 }
    )
  ).run();
  return {
    compact,
    summaryRequests: sim.spans.filter(span => span.kind === 'summary').length,
    ...metrics(sim),
  };
});
assert.equal(
  earlyCompaction.find(row => row.compact === 'summary').summaryRequests,
  1
);
assert.equal(
  earlyCompaction.find(row => row.compact === 'summary').verified,
  1
);

const ttl = ['start', 'completion'].map(cacheTtlOrigin => {
  const sim = new Simulator(
    flow(
      'TTL origin',
      [{ id: 'a' }],
      [request('one', 'a'), request('two', 'a', ['one'])],
      { cacheAvailable: 'firstToken', cacheTtl: 1000, cacheTtlOrigin }
    )
  ).run();
  return { cacheTtlOrigin, ...metrics(sim) };
});
assert.equal(ttl[0].cached, 0);
assert.equal(ttl[1].cached, 1500);

const economics = [1, 1.25, 2.5, 5].map(cacheWriteMultiplier => {
  const sim = new Simulator(
    flow(
      'Write break-even',
      [{ id: 'a' }],
      [request('one', 'a'), request('two', 'a', ['one'])],
      { cacheWriteMultiplier }
    )
  ).run();
  return { cacheWriteMultiplier, ...metrics(sim) };
});
const coldCost = new Simulator(
  flow(
    'Cold control',
    [{ id: 'a' }],
    [request('one', 'a'), request('two', 'a', ['one'])],
    { cache: 'off' }
  )
).run().metrics.cost;
assert.ok(economics[0].cost < coldCost);
assert.ok(economics.at(-1).cost > coldCost);

const layers = new Simulator(
  flow(
    'Layer lifetimes',
    [{ id: 'a', grants: ['localRead', 'write'], prefixLayout: 'toolsFirst' }],
    [
      {
        id: 'read',
        type: 'tool',
        agent: 'a',
        tokens: 1000,
        evidence: ['fact'],
      },
      {
        id: 'memo',
        type: 'tool',
        agent: 'a',
        tokens: 1000,
        evidence: ['fact'],
        memoKey: 'shared-read',
        after: ['read'],
      },
      {
        id: 'memo-again',
        type: 'tool',
        agent: 'a',
        tokens: 1000,
        evidence: ['fact'],
        memoKey: 'shared-read',
        after: ['memo'],
      },
      {
        id: 'write',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'note',
        tokens: 100,
        after: ['memo-again'],
      },
      {
        id: 'recall',
        type: 'memoryRead',
        agent: 'a',
        memoryKey: 'note',
        after: ['write'],
      },
      request('answer', 'a', ['recall']),
      { id: 'save', agent: 'a', type: 'checkpoint', after: ['answer'] },
    ]
  )
).run();
assert.equal(layers.status, 'complete');
assert.equal(layers.metrics.memoHits, 1);
assert.equal(layers.metrics.memoryHits, 1);
const before = cacheLayers(layers);
const occupancy = layers.occupancy('a');
layers.expireCache();
assert.equal(layers.occupancy('a'), occupancy);
const afterEvict = cacheLayers(layers);
assert.ok(
  layers.memo.size &&
    layers.memory.size &&
    layers.artifacts.size &&
    layers.snapshot
);
layers.invalidateWorld();
assert.equal(layers.memo.size, 0);
assert.ok(
  [...layers.artifacts.values()].every(artifact => !artifact.evidence.length)
);
const afterDrift = cacheLayers(layers);
assert.match(
  afterDrift.find(row => row.name === 'Stored memory').state,
  /0 fresh/
);
assert.match(
  afterDrift.find(row => row.name === 'Session checkpoint').state,
  /changed/
);
console.log(
  JSON.stringify(
    {
      prefix,
      scope,
      fanout,
      affinity,
      context,
      earlyCompaction,
      ttl,
      economics: { coldCost, runs: economics },
      layers: { before, afterEvict, afterDrift },
    },
    null,
    2
  )
);
