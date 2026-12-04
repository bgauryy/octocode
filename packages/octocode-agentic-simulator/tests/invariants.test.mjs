import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
import { composeFlow } from '../src/flows.mjs';

function generatedFlow(seed) {
  let state = seed;
  const pick = n => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state % n;
  };
  const agents = Array.from({ length: 1 + pick(5) }, (_, i) => ({
    id: `a${i}`,
    scope: `scope${i % 2}`,
    window: 2500 + pick(12000),
    reserve: 700,
    prefix: 700,
    tools: 200,
  }));
  const nodes = [];
  const types = [
    'llm',
    'tool',
    'message',
    'memoryRead',
    'memoryWrite',
    'user',
    'load',
    'wait',
    'cache',
  ];
  for (let i = 0; i < 25; i++) {
    const type = types[pick(types.length)];
    const agent = agents[pick(agents.length)].id;
    const node = {
      id: `n${i}`,
      type,
      agent,
      after: i && pick(3) ? [`n${pick(i)}`] : [],
      at: pick(1000),
      tokens: pick(1800),
      output: 100 + pick(400),
      duration: 1 + pick(1000),
      failures: pick(6) === 0 ? 1 : 0,
    };
    if (type === 'message')
      Object.assign(node, {
        to: agents[pick(agents.length)].id,
        mode: ['brief', 'full', 'summary'][pick(3)],
      });
    if (type === 'tool')
      Object.assign(node, { memoKey: `key${pick(3)}`, readOnly: !!pick(5) });
    if (type === 'cache')
      Object.assign(node, { operation: pick(2) ? 'evict' : 'prefix' });
    if (type.startsWith('memory'))
      Object.assign(node, { memoryKey: `memory${pick(4)}` });
    nodes.push(node);
  }
  return {
    version: 1,
    name: `Seed ${seed}`,
    agents,
    nodes,
    policies: {
      cache: ['off', 'agent', 'shared'][pick(3)],
      cacheAvailable: pick(2) ? 'completion' : 'firstToken',
      cacheTtlOrigin: pick(2) ? 'completion' : 'start',
      cacheTtl: pick(5000),
      cacheFloor: pick(2400),
      cacheWriteMultiplier: 1 + pick(3),
      warmBarrier: !!pick(2),
      cachedTpmWeight: pick(2),
      compact: ['off', 'mask', 'summary'][pick(3)],
      offload: !!pick(2),
      keepTail: pick(4),
      concurrency: 1 + pick(5),
      toolConcurrency: 1 + pick(4),
      tpm: 3000 + pick(50000),
      rpm: 5 + pick(50),
      budget: 0.03 + pick(100) / 100,
      budgetMode: 'reserve',
      toolFee: 0.001,
      memoryReadFee: 0.002,
      memoryWriteFee: 0.003,
      maxTime: 180000,
      maxEvents: 3000,
    },
  };
}

test('240 varied DAGs preserve cost, capacity, admission and termination invariants at every step', () => {
  for (let seed = 1; seed <= 240; seed++) {
    const s = new Simulator(generatedFlow(seed));
    let previousTime = 0,
      steps = 0;
    while (s.status === 'ready') {
      s.step();
      assert.ok(++steps <= 4000, `seed ${seed}: no termination`);
      assert.ok(s.time >= previousTime, `seed ${seed}: time reversed`);
      previousTime = s.time;
      assert.ok(
        s.metrics.cost + s.reserved <= s.p.budget + 1e-10,
        `seed ${seed}: reserved cost overshot`
      );
      assert.ok(
        s.active.filter(e => ['llm', 'summary'].includes(e.kind)).length <=
          s.p.concurrency
      );
      assert.ok(
        s.active.filter(e => e.kind === 'tool').length <= s.p.toolConcurrency
      );
    }
    assert.equal(s.active.length, 0);
    assert.equal(s.reserved, 0);
    assert.ok(Number.isFinite(s.metrics.cost) && s.metrics.cost >= 0);
    const billed = s.events
      .filter(e => ['usage', 'service-cost'].includes(e.type))
      .reduce((sum, e) => sum + e.cost, 0);
    assert.ok(
      Math.abs(billed - s.metrics.cost) < 1e-10,
      `seed ${seed}: event ledger mismatch`
    );
    assert.ok(
      Math.abs(
        s.metrics.modelCost +
          s.metrics.memoryCost +
          s.metrics.toolCost -
          s.metrics.cost
      ) < 1e-10
    );
    for (const span of s.spans.filter(e =>
      ['llm', 'summary'].includes(e.kind)
    )) {
      const a = s.agents.get(span.agent);
      assert.ok(
        span.input + (span.kind === 'summary' ? span.output : a.reserve) <=
          a.window,
        `seed ${seed}: context overflow admitted`
      );
      assert.ok(span.hit >= 0 && span.hit <= span.input);
      assert.ok(span.writes >= 0 && span.writes + span.hit <= span.input);
    }
    if (s.status === 'complete')
      assert.ok([...s.tasks.values()].every(t => t.status === 'done'));
  }
});

test('module composition rejects missing local task IDs rather than inventing undefined IDs', () => {
  assert.throws(
    () =>
      composeFlow({
        name: 'Invalid local task',
        agents: [{ id: 'a' }],
        modules: [{ id: 'module', nodes: [{ type: 'llm', agent: 'a' }] }],
      }),
    /Task id/
  );
});

test('module composition namespaces local reply and acknowledgement references', () => {
  const reply = composeFlow({
    name: 'Namespaced request and reply',
    agents: [{ id: 'lead' }, { id: 'worker' }],
    modules: [
      {
        id: 'work',
        nodes: [
          {
            id: 'request',
            type: 'message',
            agent: 'lead',
            to: 'worker',
            replyRequired: true,
          },
          {
            id: 'reply',
            type: 'message',
            agent: 'worker',
            to: 'lead',
            after: ['request'],
            replyTo: 'request',
            replyOutcome: 'completed',
          },
        ],
      },
    ],
  });
  assert.equal(reply.nodes[1].replyTo, 'work__request');
  assert.equal(new Simulator(reply).run().status, 'complete');

  const ack = composeFlow({
    name: 'Namespaced acknowledgement',
    agents: [{ id: 'lead' }, { id: 'worker' }],
    modules: [
      {
        id: 'work',
        nodes: [
          {
            id: 'notice',
            type: 'message',
            agent: 'lead',
            to: 'worker',
            requiresAck: true,
          },
          {
            id: 'receipt',
            type: 'ack',
            agent: 'worker',
            after: ['notice'],
            acknowledges: ['notice'],
          },
        ],
      },
    ],
  });
  assert.deepEqual(ack.nodes[1].acknowledges, ['work__notice']);
  assert.equal(new Simulator(ack).run().status, 'complete');

  const pool = composeFlow({
    name: 'Namespaced pool assignment',
    agents: [{ id: 'a' }, { id: 'b' }],
    modules: [
      {
        id: 'work',
        nodes: [
          {
            id: 'dispatch',
            type: 'llm',
            agent: 'a',
            agentPool: ['a', 'b'],
            poolRelease: 'read',
          },
          {
            id: 'read',
            type: 'tool',
            agent: 'a',
            agentFrom: 'dispatch',
            after: ['dispatch'],
          },
        ],
      },
    ],
  });
  assert.equal(pool.nodes[0].poolRelease, 'work__read');
  assert.equal(pool.nodes[1].agentFrom, 'work__dispatch');
});
