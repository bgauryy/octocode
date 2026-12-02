import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { scenario, scenarios } from '../src/scenarios.mjs';
import { validateFlow } from '../src/schema.mjs';
import { artifactFor } from '../src/context.mjs';

const custom = (nodes, policies = {}, agents = [{ id: 'a' }, { id: 'b' }]) => ({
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
  assert.ok(postpaid.findings.some(f => f.code === 'budget-overshoot'));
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
    [{ memoryTtl: 0 }, [{ id: 'a' }, { id: 'b' }]],
    [
      {},
      [
        { id: 'a', scope: 'private-a' },
        { id: 'b', scope: 'private-b' },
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
