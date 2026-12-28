import { test } from 'node:test';
import assert from 'node:assert/strict';
import { timing } from '../../../packages/octocode-benchmark/scripts/timing.mjs';

test('overlapping action windows count once and do not charge model wait to tools', () => {
  const clock = timing();
  const action = (event, id, ms) =>
    clock.record(
      { type: `item.${event}`, item: { id, type: 'mcp_tool_call' } },
      ms
    );
  clock.record({ type: 'thread.started' }, 10);
  action('started', 'A', 30);
  action('started', 'B', 40);
  action('completed', 'B', 50);
  action('completed', 'A', 70);
  clock.record({ type: 'error', message: '429 Too Many Requests' }, 80);
  action('started', 'C', 90);
  action('completed', 'C', 110);
  clock.record({ type: 'turn.completed' }, 150);
  const r = clock.finish(155);
  assert.equal(r.actionMs, 60);
  assert.deepEqual(r.durationsMs, [40, 10, 20]);
  assert.equal(r.beforeFirstMs, 30);
  assert.equal(r.postTurnMs, 5);
  assert.equal(r.wallMs, 155);
  assert.equal(r.reconnects, 1);
  assert.equal(r.rateLimits, 1);
});
test('timing handles a tool-free turn and rejects unpaired actions', () => {
  const t = timing();
  t.record({ type: 'turn.completed' }, 1);
  assert.equal(t.finish(2).beforeFirstMs, null);
  const item = { id: 'A', type: 'command_execution' };
  assert.throws(() => timing().record({ type: 'item.completed', item }, 1));
  const partial = timing();
  partial.record({ type: 'item.started', item }, 1);
  assert.throws(() => partial.finish(2));
});
