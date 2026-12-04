import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { scenario, scenarios } from '../src/scenarios.mjs';
import { validateFlow } from '../src/schema.mjs';
import { artifactFor } from '../src/context.mjs';

const custom = (
  nodes,
  policies = {},
  agents = [
    { id: 'a', grants: ['localRead', 'externalRead', 'write', 'egress'] },
    { id: 'b', grants: ['localRead', 'externalRead', 'write', 'egress'] },
  ]
) => ({
  version: 1,
  name: 'Contract fixture',
  agents,
  nodes,
  policies,
});
const change = (flow, policies) => ({
  ...flow,
  policies: { ...flow.policies, ...policies },
});
const reach = (s, predicate) => {
  for (let i = 0; i < 200 && s.status === 'ready' && !predicate(); i++)
    s.step();
  assert.ok(predicate());
};

for (const [id] of scenarios)
  test(`preset ${id} settles within its declared limits`, () => {
    const s = new Simulator(scenario(id)).run();
    assert.ok(['complete', 'blocked'].includes(s.status));
    assert.equal(s.active.length, 0);
    assert.equal(s.reserved, 0);
    assert.ok(s.time <= s.p.maxTime);
    if (['loss', 'overflow', 'budget'].includes(id))
      assert.equal(s.status, 'blocked');
    else assert.equal(s.status, 'complete');
  });
test('cache discounts billing without shrinking context or changing verified facts', () => {
  const f = scenario();
  const a = new Simulator(f).run(),
    b = new Simulator(change(f, { cache: 'off' })).run();
  assert.equal(a.metrics.input, b.metrics.input);
  assert.ok(a.metrics.cost < b.metrics.cost);
  for (const agent of f.agents)
    assert.equal(a.occupancy(agent.id), b.occupancy(agent.id));
  assert.deepEqual([...a.verified], [...b.verified]);
});
test('shared cache first-response barrier trades elapsed time for cache reuse', () => {
  const f = scenario('stampede');
  const cold = new Simulator(f).run(),
    barrier = new Simulator(change(f, { warmBarrier: true })).run();
  assert.equal(barrier.status, 'complete');
  assert.ok(barrier.metrics.cached > cold.metrics.cached);
  assert.ok(barrier.time > cold.time);
  assert.equal(cold.verified.size, barrier.verified.size);
});
test('all cost events reconcile exactly and ordinary calls fit their agent window', () => {
  const s = new Simulator(scenario('pipeline')).run();
  const events = s.events.filter(e => e.type === 'usage');
  assert.equal(events.length, s.metrics.requests);
  assert.equal(
    events.reduce((n, e) => n + e.input, 0),
    s.metrics.input
  );
  assert.ok(
    Math.abs(events.reduce((n, e) => n + e.cost, 0) - s.metrics.cost) < 1e-12
  );
  for (const span of s.spans.filter(
    e => e.kind === 'llm' || e.kind === 'summary'
  )) {
    const a = s.agents.get(span.agent);
    assert.ok(
      span.input + (span.kind === 'summary' ? span.output : a.reserve) <=
        a.window
    );
    assert.ok(span.hit <= span.input);
  }
});
test('parallel provider spans never exceed configured concurrency', () => {
  const s = new Simulator(
    change(scenario('swarm', { workers: 6 }), { concurrency: 2 })
  ).run();
  for (const span of s.spans.filter(
    e => e.kind === 'llm' || e.kind === 'summary'
  )) {
    const count = s.spans.filter(
      e =>
        ['llm', 'summary'].includes(e.kind) &&
        e.start <= span.start &&
        e.end > span.start
    ).length;
    assert.ok(count <= 2);
  }
});
test('required acknowledgements and replies gate flow completion', () => {
  const ackFlow = custom([
    {
      id: 'notice',
      type: 'message',
      agent: 'a',
      to: 'b',
      requiresAck: true,
    },
    {
      id: 'receipt',
      type: 'ack',
      agent: 'b',
      after: ['notice'],
      acknowledges: ['notice'],
    },
  ]);
  assert.equal(new Simulator(ackFlow).run().status, 'complete');
  const missing = new Simulator({
    ...ackFlow,
    nodes: ackFlow.nodes.slice(0, 1),
  }).run();
  assert.equal(missing.status, 'blocked');
  assert.equal(missing.findings[0].code, 'unacknowledged-delivery');

  const replyFlow = custom([
    {
      id: 'request',
      type: 'message',
      agent: 'a',
      to: 'b',
      replyRequired: true,
    },
    {
      id: 'reply',
      type: 'message',
      agent: 'b',
      to: 'a',
      after: ['request'],
      replyTo: 'request',
      replyOutcome: 'completed',
    },
  ]);
  const replied = new Simulator(replyFlow).run();
  assert.equal(replied.status, 'complete');
  assert.equal(replied.deliveries.get('request').replyOutcome, 'completed');
  const bothRequired = {
    ...replyFlow,
    nodes: [
      { ...replyFlow.nodes[0], requiresAck: true },
      replyFlow.nodes[1],
      {
        id: 'receipt',
        type: 'ack',
        agent: 'b',
        after: ['request'],
        acknowledges: ['request'],
      },
    ],
  };
  const replyWithoutAck = new Simulator({
    ...bothRequired,
    nodes: bothRequired.nodes.slice(0, 2),
  }).run();
  assert.equal(replyWithoutAck.status, 'blocked');
  const bothDone = new Simulator(bothRequired).run();
  assert.equal(bothDone.status, 'complete');
  assert.equal(
    bothDone.deliveries.get('request').status,
    'acknowledged-and-replied'
  );
  assert.throws(
    () =>
      new Simulator({
        ...replyFlow,
        nodes: replyFlow.nodes.map(n => ({ ...n, after: [] })),
      }),
    /reply must depend/
  );
});
test('RPM admission waits in virtual time rather than violating quota', () => {
  const f = custom(
    [
      { id: 'x', type: 'llm', agent: 'a' },
      { id: 'y', type: 'llm', agent: 'b' },
    ],
    { rpm: 1 }
  );
  const s = new Simulator(f).run();
  assert.equal(s.status, 'complete');
  const spans = s.spans.filter(e => e.kind === 'llm');
  assert.ok(spans[1].start - spans[0].start >= 60000);
});
test('an individual request above TPM refuses rather than waiting forever', () => {
  const s = new Simulator(
    custom([{ id: 'x', type: 'llm', agent: 'a' }], { tpm: 10 })
  ).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.requests, 0);
  assert.equal(s.findings[0].code, 'request-rate-cap');
});
test('reserved budgets cannot overshoot, postpaid budgets can', () => {
  const f = custom(
    [
      { id: 'x', type: 'llm', agent: 'a', output: 500 },
      { id: 'y', type: 'llm', agent: 'b', output: 500 },
    ],
    {
      inputPrice: 0,
      cachedPrice: 0,
      outputPrice: 1500,
      budget: 1,
      concurrency: 2,
      budgetMode: 'postpaid',
    }
  );
  const postpaid = new Simulator(f).run(),
    reserve = new Simulator(change(f, { budgetMode: 'reserve' })).run();
  assert.equal(postpaid.metrics.cost, 1.5);
  assert.ok(
    postpaid.findings.some(finding => finding.code === 'budget-overshoot')
  );
  assert.equal(reserve.metrics.cost, 0.75);
  assert.equal(reserve.status, 'blocked');
});
test('artifact locators do not imply recoverable evidence', () => {
  const s = new Simulator(scenario('loss')).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.verified.size, 0);
  assert.ok(s.artifacts.size > 0);
  assert.equal(s.tasks.get('synthesize').status, 'skipped');
});
test('zero artifact cap is unlimited; injected failure is a separate policy', () => {
  const f = scenario();
  assert.equal(
    new Simulator(change(f, { artifactCap: 0 })).run().status,
    'complete'
  );
  assert.equal(
    new Simulator(change(f, { captureFailure: true })).run().status,
    'blocked'
  );
});
test('head/tail retention matches recorded ASCII evidence fixture', () => {
  for (const cap of [0, 128]) {
    const a = artifactFor(
      { id: 'probe', tokens: 500, evidence: ['sentinel'] },
      { artifactCap: cap, captureFailure: false }
    );
    assert.equal(a.evidence.length, cap === 0 ? 1 : 0);
    assert.equal(a.size - a.saved, cap === 0 ? 0 : 372);
  }
});
test('summary requests are accounted for and preserved locators recover dropped facts', () => {
  const s = new Simulator(change(scenario('pipeline'), { retention: 0 })).run();
  assert.equal(s.status, 'complete');
  assert.ok(s.metrics.compactions > 0);
  assert.ok(s.spans.some(e => e.kind === 'summary' && e.cost > 0));
  assert.equal(s.verified.size, 6);
});
test('oversized summary cannot magically free context without an admitted request', () => {
  const f = custom(
    [
      { id: 'read', type: 'tool', agent: 'a', tokens: 9000 },
      { id: 'read2', type: 'tool', agent: 'a', tokens: 3000, after: ['read'] },
      { id: 'think', type: 'llm', agent: 'a', after: ['read2'] },
    ],
    { offload: false, compact: 'summary', keepTail: 0 },
    [{ id: 'a', window: 5000 }]
  );
  const s = new Simulator(f).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.requests, 0);
  assert.equal(s.findings[0].code, 'summary-overflow');
});
test('read memoization saves executions, never caches mutations', () => {
  const f = custom([
    { id: 'one', type: 'tool', agent: 'a', memoKey: 'q', tokens: 1000 },
    {
      id: 'two',
      type: 'tool',
      agent: 'a',
      memoKey: 'q',
      tokens: 1000,
      after: ['one'],
    },
    { id: 'write', type: 'tool', agent: 'a', readOnly: false, after: ['two'] },
    {
      id: 'three',
      type: 'tool',
      agent: 'a',
      memoKey: 'q',
      tokens: 1000,
      after: ['write'],
    },
  ]);
  const s = new Simulator(f).run();
  assert.equal(s.metrics.memoHits, 1);
  assert.equal(s.metrics.tools, 3);
});
test('retry errors remain in context and failures are bounded', () => {
  const s = new Simulator(
    custom([{ id: 'bad', type: 'tool', agent: 'a', failures: 4 }], {
      retries: 2,
    })
  ).run();
  assert.equal(s.metrics.retries, 2);
  assert.equal(s.metrics.tools, 3);
  assert.equal(s.status, 'blocked');
  assert.equal(
    s.agents.get('a').blocks.filter(b => b.kind === 'error').length,
    3
  );
});
test('checkpoint and journal prevent duplicate action after committed-before-ack crash', () => {
  const s = new Simulator(scenario('recovery'));
  reach(s, () => s.journal.has('publish'));
  assert.equal(s.journal.get('publish').status, 'committed');
  const cost = s.metrics.cost;
  s.crash();
  assert.equal(s.occupancy('lead'), 0);
  s.resume();
  s.run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.actions, 1);
  assert.equal(s.metrics.cost, cost);
  assert.equal(s.journal.get('publish').status, 'acknowledged');
});
test('resume restores the checkpoint receipt state, not post-checkpoint deliveries', () => {
  const s = new Simulator(
    custom([
      {
        id: 'request',
        type: 'message',
        agent: 'a',
        to: 'b',
        replyRequired: true,
      },
      { id: 'checkpoint', type: 'checkpoint', agent: 'a', after: ['request'] },
      {
        id: 'reply',
        type: 'message',
        agent: 'b',
        to: 'a',
        after: ['request', 'checkpoint'],
        replyTo: 'request',
        replyOutcome: 'completed',
      },
      { id: 'tail', type: 'wait', agent: 'a', duration: 10, after: ['reply'] },
    ])
  );
  reach(s, () => s.tasks.get('checkpoint').status === 'done');
  reach(s, () => s.tasks.get('reply').status === 'done');
  assert.equal(s.deliveries.get('request').replied, true);
  s.crash();
  assert.equal(s.resume(), true);
  assert.equal(s.deliveries.get('request').replied, false);
  s.run();
  assert.equal(s.status, 'complete');
  assert.equal(s.deliveries.get('request').replied, true);
});
test('crash without checkpoint cannot resume', () => {
  const s = new Simulator(scenario());
  s.crash();
  assert.equal(s.resume(), false);
  assert.equal(s.status, 'crashed');
});
test('action approval pauses instead of silently granting permission', () => {
  const s = new Simulator(
    custom([{ id: 'send', type: 'action', agent: 'a', approved: false }])
  ).run();
  assert.equal(s.status, 'approval');
  assert.equal(s.metrics.actions, 0);
  s.approve();
  s.run();
  assert.equal(s.metrics.actions, 1);
});
test('cancellation settles outstanding reservations and prevents orphan requests', () => {
  const s = new Simulator(scenario('swarm', { workers: 6 }));
  reach(s, () => s.active.length > 0);
  s.stop();
  assert.equal(s.active.length, 0);
  assert.equal(s.reserved, 0);
  const requests = s.metrics.requests;
  s.run();
  assert.equal(s.metrics.requests, requests);
  assert.ok(
    [...s.tasks.values()].every(
      t => t.status !== 'running' && t.status !== 'pending'
    )
  );
});
test('queued provider requests do not append future task input before admission', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'occupy', type: 'llm', agent: 'b', output: 100, duration: 1000 },
        { id: 'first', type: 'llm', agent: 'a', tokens: 100, output: 100 },
        { id: 'second', type: 'llm', agent: 'a', tokens: 200, output: 100 },
      ],
      { concurrency: 1, requestLatency: 0, outputPerSecond: 100000 }
    )
  );
  s.step();
  assert.equal(s.tasks.get('first').inputAdded, false);
  assert.equal(s.tasks.get('second').inputAdded, false);
  assert.equal(s.occupancy('a'), 1500);
  s.run();
  assert.equal(s.spans.find(span => span.task === 'first').input, 1600);
  assert.equal(s.spans.find(span => span.task === 'second').input, 1900);
});
test('cache eviction leaves context unchanged', () => {
  const s = new Simulator(scenario());
  s.step();
  const tokens = s.occupancy('lead');
  s.expireCache();
  assert.equal(tokens, s.occupancy('lead'));
  assert.equal(s.caches.length, 0);
});
test('steering preserves existing prefix identity', () => {
  const s = new Simulator(scenario());
  const prefix = s.agents.get('lead').blocks[0].key;
  s.steer('lead');
  assert.equal(s.agents.get('lead').blocks[0].key, prefix);
  assert.equal(s.occupancy('lead'), 1820);
});
test('invalid cycles, references, non-finite policies and output ceilings fail at import', () => {
  for (const f of [
    custom([{ id: 'x', type: 'llm', agent: 'a', after: ['x'] }]),
    custom([{ id: 'x', type: 'llm', agent: 'a', after: ['missing'] }]),
    custom([{ id: 'x', type: 'llm', agent: 'missing' }]),
    custom([{ id: 'x', type: 'llm', agent: 'a', output: 5000 }]),
    custom([{ id: 'x', type: 'llm', agent: 'a' }], { concurrency: NaN }),
  ])
    assert.throws(() => validateFlow(f));
});
test('time and event guards terminate bounded work', () => {
  for (const p of [{ maxTime: 1 }, { maxEvents: 1 }]) {
    const s = new Simulator(change(scenario(), p)).run();
    assert.equal(s.status, 'blocked');
    assert.equal(s.active.length, 0);
  }
});
test('deterministic export and input immutability', () => {
  const f = scenario('swarm');
  const original = structuredClone(f);
  const a = new Simulator(f).run(),
    b = new Simulator(f).run();
  assert.deepEqual(a.export(), b.export());
  assert.deepEqual(f, original);
});

test('timed user event waits for active request; other-agent events arrive on time', () => {
  const s = new Simulator(
    custom([
      { id: 'request', type: 'llm', agent: 'a', output: 500 },
      { id: 'steer', type: 'user', agent: 'a', at: 100, tokens: 123 },
      { id: 'external', type: 'user', agent: 'b', at: 100, tokens: 222 },
    ])
  ).run();
  const span = id => s.spans.find(e => e.task === id);
  assert.equal(span('external').start, 100);
  assert.equal(span('steer').start, span('request').end);
  assert.ok(
    s.agents.get('a').blocks.some(b => b.kind === 'user' && b.tokens === 123)
  );
});
test('cache TTL changes billing but not window occupancy', () => {
  const nodes = [
    { id: 'first', type: 'llm', agent: 'a' },
    { id: 'pause', type: 'wait', agent: 'a', duration: 2000, after: ['first'] },
    { id: 'next', type: 'llm', agent: 'a', after: ['pause'] },
  ];
  const cold = new Simulator(custom(nodes, { cacheTtl: 1000 })).run();
  const warm = new Simulator(custom(nodes, { cacheTtl: 10000 })).run();
  assert.equal(cold.spans.find(e => e.task === 'next').hit, 0);
  assert.ok(warm.spans.find(e => e.task === 'next').hit > 0);
  assert.equal(cold.occupancy('a'), warm.occupancy('a'));
});
test('prefix edits invalidate reuse and recalled memory cannot prove primary evidence', () => {
  const s = new Simulator(
    custom([
      { id: 'first', type: 'llm', agent: 'a' },
      {
        id: 'edit',
        type: 'cache',
        operation: 'prefix',
        agent: 'a',
        after: ['first'],
      },
      { id: 'next', type: 'llm', agent: 'a', after: ['edit'] },
      {
        id: 'memory',
        type: 'memory',
        agent: 'a',
        tokens: 100,
        evidence: ['claim'],
        after: ['next'],
      },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['claim'],
        after: ['memory'],
      },
    ])
  ).run();
  assert.equal(s.spans.find(e => e.task === 'next').hit, 0);
  assert.equal(s.status, 'blocked');
});
test('source drift invalidates evidence until primary bytes are re-read', () => {
  const s = new Simulator(
    custom([
      { id: 'read', type: 'tool', agent: 'a', tokens: 500, evidence: ['fact'] },
      { id: 'drift', type: 'world', agent: 'a', after: ['read'] },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['drift'],
      },
    ])
  ).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.verified.size, 0);
  const recovered = new Simulator(scenario('events')).run();
  assert.equal(recovered.status, 'complete');
  assert.equal(recovered.verified.size, 1);
});

test('tool result from an in-flight old revision cannot verify the new world', () => {
  const s = new Simulator(
    custom([
      {
        id: 'read',
        type: 'tool',
        agent: 'a',
        tokens: 500,
        duration: 1000,
        evidence: ['fact'],
      },
      { id: 'drift', type: 'world', agent: 'b', at: 100, duration: 1 },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['read', 'drift'],
      },
    ])
  ).run();
  assert.equal(s.status, 'blocked');
  assert.ok(s.findings.some(f => f.code === 'stale-tool-result'));
});

test('a successful mutation invalidates old evidence without invalidating its own result', () => {
  const s = new Simulator(
    custom([
      {
        id: 'write',
        type: 'tool',
        agent: 'a',
        readOnly: false,
        tokens: 500,
        evidence: ['after-write'],
      },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['after-write'],
        after: ['write'],
      },
    ])
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(s.verified.has('after-write'), true);
  assert.equal(
    s.findings.some(f => f.code === 'stale-tool-result'),
    false
  );
});

test('memory backend fees and later model input are separate charges', () => {
  const s = new Simulator(
    custom(
      [
        {
          id: 'write',
          type: 'memoryWrite',
          agent: 'a',
          memoryKey: 'lead',
          tokens: 500,
        },
        {
          id: 'read',
          type: 'memoryRead',
          agent: 'b',
          memoryKey: 'lead',
          tokens: 200,
          after: ['write'],
        },
        { id: 'use', type: 'llm', agent: 'b', after: ['read'] },
      ],
      {
        memoryReadFee: 0.01,
        memoryWriteFee: 0.02,
        memoryReadPrice: 2,
        memoryWritePrice: 4,
      }
    )
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.memoryHits, 1);
  assert.ok(
    Math.abs(s.metrics.memoryCost - (0.02 + 0.002 + 0.01 + 0.0004)) < 1e-12
  );
  assert.equal(s.spans.find(e => e.task === 'use').input, 1700);
  assert.equal(
    s.metrics.cost,
    s.metrics.memoryCost + s.metrics.modelCost + s.metrics.toolCost
  );
});
test('missing, expired, cross-scope and stale memory reads pay lookup without injecting content', () => {
  const nodes = [
    {
      id: 'write',
      type: 'memoryWrite',
      agent: 'a',
      memoryKey: 'lead',
      tokens: 500,
    },
    {
      id: 'read',
      type: 'memoryRead',
      agent: 'b',
      memoryKey: 'lead',
      after: ['write'],
    },
  ];
  for (const [policy, agents] of [
    [
      { memoryTtl: 0 },
      [
        { id: 'a', grants: ['localRead', 'write'] },
        { id: 'b', grants: ['localRead'] },
      ],
    ],
    [
      {},
      [
        { id: 'a', scope: 'private-a', grants: ['localRead', 'write'] },
        { id: 'b', scope: 'private-b', grants: ['localRead'] },
      ],
    ],
  ]) {
    const s = new Simulator(custom(nodes, policy, agents)).run();
    assert.equal(s.metrics.memoryHits, 0);
    assert.ok(s.metrics.memoryCost > 0);
    assert.equal(s.occupancy('b'), 1500);
  }
  const s = new Simulator(scenario('memory')).run();
  assert.equal(s.metrics.memoryReads, 2);
  assert.equal(s.metrics.memoryHits, 1);
  assert.equal(s.status, 'complete');
});
test('memory operations honor outstanding cost reservations and cancellation settles them', () => {
  const flow = custom(
    [
      {
        id: 'writeA',
        type: 'memoryWrite',
        agent: 'a',
        memoryKey: 'k',
        tokens: 200,
        duration: 1000,
      },
      {
        id: 'writeB',
        type: 'memoryWrite',
        agent: 'b',
        memoryKey: 'k',
        tokens: 200,
        duration: 2000,
      },
    ],
    { budget: 0.03, memoryWriteFee: 0.02 }
  );
  const s = new Simulator(flow).run();
  assert.equal(s.metrics.memoryWrites, 1);
  assert.equal(s.metrics.cost, 0.02);
  assert.equal(s.reserved, 0);
  const c = new Simulator({
    ...flow,
    policies: { ...flow.policies, budget: 1 },
  });
  c.step();
  assert.equal(c.active.length, 1);
  c.stop();
  assert.equal(c.metrics.memoryCost, 0.04);
  assert.equal(c.reserved, 0);
});
test('tool slots are separate from provider slots, and memo hits avoid backend fees', () => {
  const flow = custom(
    [
      {
        id: 'one',
        type: 'tool',
        agent: 'a',
        tokens: 100,
        memoKey: 'x',
        duration: 1000,
      },
      {
        id: 'two',
        type: 'tool',
        agent: 'b',
        tokens: 100,
        memoKey: 'x',
        duration: 1000,
      },
      { id: 'model', type: 'llm', agent: 'b', after: ['two'] },
    ],
    { toolConcurrency: 1, toolFee: 0.01 }
  );
  const s = new Simulator(flow).run();
  assert.equal(s.metrics.tools, 1);
  assert.equal(s.metrics.memoHits, 1);
  assert.equal(s.metrics.toolCost, 0.01);
  assert.ok(
    s.spans.find(e => e.task === 'two').start >=
      s.spans.find(e => e.task === 'one').end
  );
});
test('one-use cache writes with a premium can be more expensive than cache off', () => {
  const nodes = [{ id: 'once', type: 'llm', agent: 'a' }];
  const cached = new Simulator(
      custom(nodes, { cacheWriteMultiplier: 2 })
    ).run(),
    off = new Simulator(
      custom(nodes, { cache: 'off', cacheWriteMultiplier: 2 })
    ).run();
  assert.ok(cached.metrics.cost > off.metrics.cost);
  assert.ok(cached.metrics.cacheWriteCost > 0);
  assert.equal(off.metrics.cacheWriteCost, 0);
});
test('first-token warming lets siblings start before the first generation finishes', () => {
  const f = custom(
    [
      { id: 'one', type: 'llm', agent: 'a', output: 500 },
      { id: 'two', type: 'llm', agent: 'b', output: 500 },
    ],
    {
      cache: 'shared',
      warmBarrier: true,
      cacheAvailable: 'firstToken',
      cacheTtlOrigin: 'start',
    }
  );
  const s = new Simulator(f).run();
  const [a, b] = ['one', 'two'].map(id => s.spans.find(e => e.task === id));
  assert.equal(b.start, s.p.requestLatency);
  assert.ok(b.start < a.end);
  assert.equal(b.hit, 1500);
});
test('request-start TTL can expire during a long generation', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'one', type: 'llm', agent: 'a', output: 500 },
        { id: 'two', type: 'llm', agent: 'a', after: ['one'] },
      ],
      { cacheTtl: 1000, cacheTtlOrigin: 'start', cacheAvailable: 'firstToken' }
    )
  ).run();
  assert.equal(s.spans.find(e => e.task === 'two').hit, 0);
});

test('tool memoization is isolated by scope', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'aRead', type: 'tool', agent: 'a', tokens: 100, memoKey: 'same' },
        {
          id: 'bRead',
          type: 'tool',
          agent: 'b',
          tokens: 100,
          memoKey: 'same',
          after: ['aRead'],
        },
      ],
      {},
      [
        { id: 'a', scope: 'tenant-a' },
        { id: 'b', scope: 'tenant-b' },
      ]
    )
  ).run();
  assert.equal(s.metrics.memoHits, 0);
  assert.equal(s.metrics.tools, 2);
});
test('mutation invalidates earlier evidence just like a world-change event', () => {
  const s = new Simulator(
    custom([
      { id: 'read', type: 'tool', agent: 'a', tokens: 100, evidence: ['fact'] },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['read'],
      },
      {
        id: 'edit',
        type: 'tool',
        agent: 'a',
        readOnly: false,
        after: ['check'],
      },
      {
        id: 'checkAgain',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['edit'],
      },
    ])
  ).run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.verified.size, 0);
});
test('completed tasks cannot claim completion after evidence obligations become stale', () => {
  const s = new Simulator(
    custom([
      { id: 'read', type: 'tool', agent: 'a', tokens: 100, evidence: ['fact'] },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['read'],
      },
      { id: 'drift', type: 'world', agent: 'a', after: ['check'] },
    ])
  ).run();
  assert.equal(s.status, 'blocked');
  assert.ok(s.findings.some(f => f.code === 'stale-verification'));
});

test('resume after external source drift cannot restore stale verification', () => {
  const s = new Simulator(
    custom([
      { id: 'read', type: 'tool', agent: 'a', tokens: 100, evidence: ['fact'] },
      {
        id: 'check',
        type: 'verify',
        agent: 'a',
        requires: ['fact'],
        after: ['read'],
      },
      { id: 'finish', type: 'wait', agent: 'a', after: ['check'] },
    ])
  );
  reach(s, () => s.tasks.get('check').status === 'done');
  assert.equal(s.checkpoint(), true);
  s.invalidateWorld();
  s.crash();
  s.resume();
  s.run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.verified.size, 0);
  assert.ok(s.events.some(e => e.type === 'resume-drift'));
});

test('warm barrier never waits on another scope that cannot supply a cache hit', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'aCall', type: 'llm', agent: 'a' },
        { id: 'bCall', type: 'llm', agent: 'b' },
      ],
      { cache: 'shared', warmBarrier: true, cacheAvailable: 'firstToken' },
      [
        { id: 'a', scope: 'one' },
        { id: 'b', scope: 'two' },
      ]
    )
  ).run();
  assert.equal(s.spans.find(e => e.task === 'aCall').start, 0);
  assert.equal(s.spans.find(e => e.task === 'bCall').start, 0);
});

test('cached TPM weight changes admission timing without changing billed input', () => {
  const nodes = [
    { id: 'first', type: 'llm', agent: 'a' },
    { id: 'second', type: 'llm', agent: 'a', after: ['first'] },
  ];
  const counted = new Simulator(
    custom(nodes, { tpm: 4000, cacheTtl: 120000, cachedTpmWeight: 1 })
  ).run();
  const exempt = new Simulator(
    custom(nodes, { tpm: 4000, cacheTtl: 120000, cachedTpmWeight: 0 })
  ).run();
  assert.ok(counted.time > exempt.time);
  assert.equal(counted.metrics.input, exempt.metrics.input);
  assert.equal(counted.metrics.cost, exempt.metrics.cost);
});

test('arrived steering precedes the next model turn at a safe boundary regardless of declaration order', () => {
  const s = new Simulator(
    custom([
      { id: 'one', type: 'llm', agent: 'a', output: 500 },
      { id: 'two', type: 'llm', agent: 'a', after: ['one'] },
      { id: 'steer', type: 'user', agent: 'a', at: 100, tokens: 120 },
    ])
  ).run();
  assert.ok(
    s.spans.find(e => e.task === 'steer').end <=
      s.spans.find(e => e.task === 'two').start
  );
});
test('warm barrier skips prefixes below the floor and prefixes expired before availability', () => {
  const nodes = [
    { id: 'one', type: 'llm', agent: 'a' },
    { id: 'two', type: 'llm', agent: 'b' },
  ];
  for (const p of [
    { cacheFloor: 4096 },
    { cacheTtl: 0 },
    { cacheTtl: 100, cacheTtlOrigin: 'start', cacheAvailable: 'firstToken' },
  ]) {
    const s = new Simulator(
      custom(nodes, { ...p, cache: 'shared', warmBarrier: true })
    ).run();
    assert.equal(s.spans.find(e => e.task === 'two').start, 0);
  }
});

test('queued model re-evaluates compaction when tool output changes its context', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'hog', type: 'llm', agent: 'a', output: 1000 },
        { id: 'queued', type: 'llm', agent: 'b' },
        { id: 'tool', type: 'tool', agent: 'b', tokens: 3000, duration: 100 },
      ],
      { concurrency: 1, compact: 'mask', threshold: 0.6, offload: false },
      [{ id: 'a' }, { id: 'b', window: 4000 }]
    )
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.compactions, 1);
  assert.ok(s.spans.find(e => e.task === 'queued').input + 1000 <= 4000);
});
test('empty tool results cannot contain primary evidence', () => {
  assert.throws(
    () =>
      new Simulator(
        custom([
          {
            id: 'empty',
            type: 'tool',
            agent: 'a',
            tokens: 0,
            evidence: ['claim'],
          },
        ])
      ),
    /Empty tool/
  );
  assert.deepEqual(
    artifactFor(
      { id: 'empty', tokens: 0, evidence: ['claim'] },
      { artifactCap: 0, captureFailure: false }
    ).evidence,
    []
  );
});

test('a paid summary never acts as a shared-cache warming dependency', () => {
  const s = new Simulator(
    custom(
      [
        { id: 'tool', type: 'tool', agent: 'a', tokens: 3000, duration: 100 },
        { id: 'summarize', type: 'llm', agent: 'a', after: ['tool'] },
        { id: 'independent', type: 'llm', agent: 'b', at: 101 },
      ],
      {
        cache: 'shared',
        warmBarrier: true,
        compact: 'summary',
        keepTail: 0,
        threshold: 0.4,
        offload: false,
      },
      [{ id: 'a', window: 8000 }, { id: 'b' }]
    )
  ).run();
  assert.equal(s.spans.find(e => e.task === 'independent').start, 101);
  assert.ok(s.spans.some(e => e.kind === 'summary'));
});

test('checkpoint recovery never resends a potentially executed mutation', () => {
  for (const type of ['tool', 'action']) {
    const s = new Simulator(
      custom([
        { id: 'save', type: 'checkpoint', agent: 'a' },
        {
          id: 'write',
          type,
          agent: 'a',
          after: ['save'],
          readOnly: false,
          failureMode: 'unknownOutcome',
          failures: 1,
        },
      ])
    ).run();
    assert.equal(s.journal.get('write').status, 'unknown');
    const executions = s.spans.filter(span => span.task === 'write').length;
    assert.equal(executions, 1);
    s.crash();
    assert.equal(s.resume(), true);
    s.run();
    assert.equal(s.status, 'blocked');
    assert.equal(
      s.spans.filter(span => span.task === 'write').length,
      executions
    );
  }
});

test('a committed mutating tool cannot run again from an earlier checkpoint', () => {
  const s = new Simulator(
    custom([
      { id: 'save', type: 'checkpoint', agent: 'a' },
      {
        id: 'write',
        type: 'tool',
        agent: 'a',
        after: ['save'],
        readOnly: false,
      },
      { id: 'tail', type: 'wait', agent: 'a', after: ['write'] },
    ])
  );
  reach(s, () => s.tasks.get('write').status === 'done');
  s.crash();
  assert.equal(s.resume(), true);
  s.run();
  assert.equal(s.status, 'blocked');
  assert.equal(s.metrics.tools, 1);
  assert.ok(s.findings.some(f => f.code === 'mutation-replay-refused'));
});

test('a scheduled checkpoint excludes other operations from its snapshot boundary', () => {
  for (const duration of [1, 10]) {
    const s = new Simulator(
      custom([
        { id: 'save', type: 'checkpoint', agent: 'a', duration: 1 },
        { id: 'peer', type: 'wait', agent: 'b', duration },
        { id: 'tail', type: 'wait', agent: 'a', after: ['save', 'peer'] },
      ])
    );
    reach(s, () => s.tasks.get('save').status === 'done');
    assert.equal(s.tasks.get('peer').status, 'pending');
    assert.equal(s.active.length, 0);
    s.crash();
    assert.equal(s.resume(), true);
    s.run();
    assert.equal(s.status, 'complete');
  }
});

test('buffered messages persist during recipient work and enter the next request', () => {
  const s = new Simulator(
    custom([
      { id: 'busy', type: 'tool', agent: 'b', duration: 5000 },
      { id: 'next', type: 'llm', agent: 'b', after: ['busy'] },
      {
        id: 'notice',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        at: 100,
        duration: 1,
        tokens: 500,
      },
    ])
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(
    s.events.find(event => event.type === 'message-persisted')?.time,
    101
  );
  assert.equal(s.events.find(event => event.type === 'handoff')?.time, 5000);
  assert.equal(s.spans.find(span => span.task === 'next').input, 2040);
});

test('queued handoffs enter context in persistence order', () => {
  const sim = new Simulator(
    custom([
      { id: 'busy', type: 'wait', agent: 'b', duration: 100 },
      {
        id: 'later',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        at: 20,
        duration: 1,
      },
      {
        id: 'earlier',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        at: 10,
        duration: 1,
      },
    ])
  ).run();
  assert.deepEqual(
    sim.events.filter(e => e.type === 'handoff').map(e => e.task),
    ['earlier', 'later']
  );
});

test('buffered delivery expires independently of a busy recipient', () => {
  const sim = new Simulator(
    custom([
      { id: 'busy', type: 'wait', agent: 'b', duration: 100 },
      {
        id: 'expiring',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        at: 5,
        duration: 1,
        deliveryTtl: 10,
        tokens: 100,
      },
      { id: 'dependent', type: 'llm', agent: 'b', after: ['expiring'] },
    ])
  ).run();
  assert.equal(
    sim.findings.find(event => event.code === 'message-expired')?.time,
    16
  );
  assert.equal(sim.tasks.get('dependent').status, 'skipped');
  assert.equal(sim.metrics.handoffTokens, 0);
});

test('offline recipient drains queued context on reconnect before its next turn', () => {
  const flow = custom([
    {
      id: 'send',
      type: 'message',
      agent: 'a',
      to: 'b',
      buffered: true,
      duration: 1,
      tokens: 400,
    },
    {
      id: 'expire',
      type: 'message',
      agent: 'a',
      to: 'b',
      buffered: true,
      duration: 1,
      deliveryTtl: 5,
      tokens: 900,
    },
    { id: 'turn', type: 'llm', agent: 'b' },
  ]);
  flow.agents = flow.agents.map(agent =>
    agent.id === 'b' ? { ...agent, offline: [{ from: 0, until: 30 }] } : agent
  );
  const sim = new Simulator(flow).run();
  assert.equal(
    sim.events.find(e => e.type === 'handoff' && e.task === 'send')?.time,
    30
  );
  assert.equal(sim.findings.find(f => f.code === 'message-expired')?.time, 7);
  assert.equal(sim.spans.find(span => span.task === 'turn')?.input, 1900);
  assert.equal(sim.metrics.handoffTokens, 400);
});

test('checkpoint recovery preserves an offline mailbox without republishing', () => {
  const flow = custom([
    {
      id: 'send',
      type: 'message',
      agent: 'a',
      to: 'b',
      buffered: true,
      duration: 1,
      tokens: 400,
    },
    { id: 'save', type: 'checkpoint', agent: 'a', at: 5, duration: 1 },
    { id: 'turn', type: 'llm', agent: 'b', after: ['send'] },
  ]);
  flow.agents = flow.agents.map(agent =>
    agent.id === 'b' ? { ...agent, offline: [{ from: 0, until: 30 }] } : agent
  );
  const sim = new Simulator(flow);
  reach(sim, () => sim.tasks.get('save').status === 'done');
  sim.crash();
  assert.equal(sim.resume(), true);
  sim.run();
  assert.equal(sim.status, 'complete');
  assert.equal(
    sim.events.filter(event => event.type === 'message-persisted').length,
    1
  );
  assert.equal(sim.events.find(event => event.type === 'handoff')?.time, 30);
  assert.equal(sim.spans.find(span => span.task === 'turn')?.input, 1900);
});

test('a lost acknowledgement receipt reconciles without another context insertion', () => {
  const sim = new Simulator(
    custom([
      {
        id: 'notice',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        duration: 1,
        requiresAck: true,
        tokens: 400,
      },
      {
        id: 'ack',
        type: 'ack',
        agent: 'b',
        after: ['notice'],
        acknowledges: ['notice'],
        receiptRecoveryDelay: 20,
        duration: 1,
      },
      { id: 'checkpoint', type: 'checkpoint', agent: 'a', at: 5, duration: 1 },
    ])
  );
  reach(sim, () => sim.tasks.get('checkpoint').status === 'done');
  assert.equal(sim.deliveries.get('notice').acknowledged, false);
  sim.crash();
  assert.equal(sim.resume(), true);
  sim.run();
  assert.equal(sim.status, 'complete');
  assert.equal(sim.deliveries.get('notice').acknowledged, true);
  assert.equal(
    sim.events.filter(event => event.type === 'ack-receipt-lost').length,
    1
  );
  assert.equal(
    sim.events.find(event => event.type === 'ack-reconciled')?.time,
    23
  );
  assert.equal(sim.metrics.handoffTokens, 400);
});

test('a disconnect interrupts a read, frees its slot, and retries after reconnect', () => {
  const sim = new Simulator(
    custom(
      [
        { id: 'read', type: 'tool', agent: 'a', duration: 10, tokens: 100 },
        { id: 'peer', type: 'tool', agent: 'b', at: 1, duration: 1 },
      ],
      { toolConcurrency: 1, backoff: 1 },
      [
        { id: 'a', offline: [{ from: 4, until: 12, interrupt: true }] },
        { id: 'b' },
      ]
    )
  ).run();
  assert.deepEqual(
    sim.spans.map(s => [s.task, s.start, s.end, s.status]),
    [
      ['read', 0, 4, 'interrupted'],
      ['peer', 4, 5, 'done'],
      ['read', 12, 22, 'done'],
    ]
  );
  assert.equal(sim.metrics.retries, 1);
  assert.equal(sim.status, 'complete');
});

test('a disconnect during a write keeps its outcome unknown across recovery', () => {
  const sim = new Simulator(
    custom(
      [
        { id: 'save', type: 'checkpoint', agent: 'b', duration: 1 },
        {
          id: 'write',
          type: 'tool',
          readOnly: false,
          agent: 'a',
          duration: 20,
          after: ['save'],
        },
      ],
      {},
      [
        {
          id: 'a',
          grants: ['localRead', 'write'],
          offline: [{ from: 4, until: 12, interrupt: true }],
        },
        { id: 'b' },
      ]
    )
  ).run();
  assert.equal(sim.journal.get('write').status, 'unknown');
  sim.crash();
  assert.equal(sim.resume(), true);
  sim.run();
  assert.equal(sim.status, 'blocked');
  assert.equal(sim.spans.filter(s => s.task === 'write').length, 1);
});

test('disconnect before first token does not warm a shared prefix', () => {
  const sim = new Simulator(
    custom(
      [
        { id: 'interrupted', type: 'llm', agent: 'a' },
        { id: 'sibling', type: 'llm', agent: 'b', at: 20 },
      ],
      { cache: 'shared', cacheAvailable: 'firstToken', requestLatency: 10 },
      [
        { id: 'a', offline: [{ from: 4, until: 1000, interrupt: true }] },
        { id: 'b' },
      ]
    )
  ).run();
  assert.equal(sim.spans.find(s => s.task === 'sibling')?.hit, 0);
  assert.equal(
    sim.spans.find(s => s.task === 'interrupted')?.status,
    'interrupted'
  );
});
