import assert from 'node:assert/strict';
import { test } from 'node:test';
import { replayScheduledRequests } from '../src/scheduled-replay.mjs';

const flow = {
  version: 1,
  name: 'Capture-backed scheduling',
  agents: [
    { id: 'sender' },
    { id: 'worker', offline: [{ from: 0, until: 30 }], window: 3000 },
  ],
  nodes: [
    {
      id: 'send',
      type: 'message',
      agent: 'sender',
      to: 'worker',
      buffered: true,
      duration: 1,
      tokens: 3000,
    },
    { id: 'turn', type: 'llm', agent: 'worker', after: ['send'] },
  ],
};
const trace = {
  requests: [
    {
      agent: 'captured-worker',
      span: 'worker-1',
      tools: [],
      messages: [{ role: 'user', content: 'recorded handoff' }],
      usage: { promptTokens: 1500, cachedTokens: 500, estimated: false },
    },
  ],
};
const bindings = [{ task: 'turn', agent: 'captured-worker' }];

test('captured input drives window admission after offline mailbox delivery', () => {
  const report = replayScheduledRequests(flow, trace, bindings);
  assert.equal(report.status, 'complete');
  const [attempt] = report.scheduled[0].attempts;
  assert.equal(attempt.start, 30);
  assert.equal(attempt.input, 1500);
  assert.equal(attempt.cached, 500);
  const oversized = structuredClone(trace);
  oversized.requests[0].usage.promptTokens = 3000;
  const blocked = replayScheduledRequests(flow, oversized, bindings);
  assert.equal(blocked.status, 'blocked');
  assert.equal(blocked.findings[0].code, 'context-overflow');
  assert.equal(blocked.scheduled[0].attempts.length, 0);
});

test('estimates need opt-in and bindings must match captured identity', () => {
  const estimated = structuredClone(trace);
  estimated.requests[0].usage.estimated = true;
  assert.throws(
    () => replayScheduledRequests(flow, estimated, bindings),
    /estimate opt-in/
  );
  assert.equal(
    replayScheduledRequests(flow, estimated, bindings, { allowEstimated: true })
      .status,
    'complete'
  );
  assert.throws(
    () =>
      replayScheduledRequests(flow, trace, [{ task: 'turn', agent: 'wrong' }]),
    /binding/
  );
});
