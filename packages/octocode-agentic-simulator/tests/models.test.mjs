import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Simulator } from '../src/engine.mjs';
const input = (agents, nodes, policies = {}) => ({
  version: 1,
  name: 'Model accounting',
  agents,
  nodes,
  policies,
});
test('visible output, reasoning spend and retained context are separate quantities', () => {
  const s = new Simulator(
    input(
      [
        {
          id: 'a',
          window: 5000,
          reserve: 500,
          reasoningTokens: 100,
          reasoningRetention: 0.5,
          profile: {
            inputPrice: 2,
            cachedPrice: 0.4,
            outputPrice: 8,
            reasoningPrice: 12,
            requestLatency: 50,
            outputPerSecond: 100,
          },
        },
      ],
      [
        { id: 'one', type: 'llm', agent: 'a', output: 200 },
        { id: 'two', type: 'llm', agent: 'a', output: 200, after: ['one'] },
      ]
    )
  ).run();
  assert.equal(s.status, 'complete');
  assert.equal(s.metrics.input, 3250);
  assert.equal(s.metrics.output, 400);
  assert.equal(s.metrics.reasoning, 200);
  assert.equal(s.occupancy('a'), 2000);
  assert.ok(Math.abs(s.metrics.cost - 0.0097) < 1e-12);
  assert.equal(s.time, 6100);
});
test('reasoning consumes the output budget even when none is retained', () => {
  assert.throws(
    () =>
      new Simulator(
        input(
          [{ id: 'a', reserve: 500, reasoningTokens: 400 }],
          [{ id: 'one', type: 'llm', agent: 'a', output: 200 }]
        )
      ),
    /reasoning exceeds/
  );
  const s = new Simulator(
    input(
      [{ id: 'a', reserve: 500, reasoningTokens: 300 }],
      [{ id: 'one', type: 'llm', agent: 'a', output: 200 }]
    )
  ).run();
  assert.equal(s.occupancy('a'), 1700);
  assert.equal(s.metrics.reasoning, 300);
});
test('different models or efforts cannot silently share an abstract cache lineage', () => {
  for (const overrides of [{ model: 'other' }, { effort: 'high' }]) {
    const s = new Simulator(
      input(
        [{ id: 'a' }, { id: 'b', ...overrides }],
        [
          { id: 'one', type: 'llm', agent: 'a' },
          { id: 'two', type: 'llm', agent: 'b', after: ['one'] },
        ],
        { cache: 'shared' }
      )
    ).run();
    assert.equal(s.spans.find(e => e.task === 'two').hit, 0);
  }
});
test('cache write premium uses the selected agent model price', () => {
  const s = new Simulator(
    input(
      [{ id: 'a', profile: { inputPrice: 10 } }],
      [{ id: 'one', type: 'llm', agent: 'a' }],
      { cacheWriteMultiplier: 2 }
    )
  ).run();
  assert.equal(s.metrics.cacheWriteCost, 0.015);
});
test('effort labels alone do not fabricate intelligence, tokens or speed', () => {
  const run = effort =>
    new Simulator(
      input([{ id: 'a', effort }], [{ id: 'one', type: 'llm', agent: 'a' }])
    ).run();
  const low = run('low'),
    high = run('high');
  assert.deepEqual(low.metrics, high.metrics);
  assert.equal(low.time, high.time);
});
