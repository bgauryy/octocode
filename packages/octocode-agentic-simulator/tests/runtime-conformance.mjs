// Compare the same receipt lifecycle in the real store and offline graph.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { trio } from '../../octocode-agents-communication/tests/store-support.ts';
import { replayRuntime } from '../src/runtime-replay.mjs';

test('a request remains pending until completion in the store and simulator', async t => {
  const f = await trio(t);
  const transitions = [];
  const request = await f.call(f.alice, 'send_message', {
    to: f.bob,
    parts: [{ text: 'Review' }],
    replyRequired: true,
  });
  assert.ok(request.id);
  transitions.push({ type: 'message-persisted', task: 'request', agent: 'a' });
  const pending = await f.call(f.bob, 'inbox');
  assert.ok(pending.items.some(item => item.id === request.id));
  transitions.push({ type: 'handoff', task: 'request', agent: 'a' });
  const reply = await f.call(f.bob, 'complete', {
    message: request.id,
    outcome: 'completed',
    reply: [{ text: 'Reviewed' }],
  });
  assert.ok(
    (await f.call(f.alice, 'inbox')).items.some(item => item.id === reply.id)
  );

  transitions.push({ type: 'handoff', task: 'reply', agent: 'b' });
  const flow = {
    version: 1,
    name: 'Reply conformance',
    agents: [{ id: 'a' }, { id: 'b' }],
    nodes: [
      {
        id: 'request',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        replyRequired: true,
      },
      {
        id: 'reply',
        type: 'message',
        agent: 'b',
        to: 'a',
        after: ['request'],
        at: 500,
        replyTo: 'request',
        replyOutcome: 'completed',
      },
    ],
  };
  const capture = { types: ['message-persisted', 'handoff'], transitions };
  assert.deepEqual(replayRuntime(flow, capture), {
    match: true,
    status: 'complete',
    compared: 3,
  });
  const divergent = replayRuntime(flow, {
    ...capture,
    transitions: [transitions[0], transitions[2], transitions[1]],
  });
  assert.equal(divergent.match, false);
  assert.equal(divergent.index, 1);
});

test('replaying a discarded acknowledgement finds the same durable result', async t => {
  const f = await trio(t);
  const notice = await f.call(f.alice, 'send_message', {
    to: f.bob,
    parts: [{ text: 'Receipt check' }],
  });
  assert.ok((await f.inbox(f.bob)).some(item => item.id === notice.id));
  const first = await f.call(f.bob, 'complete', { message: notice.id });
  // Inject receipt loss at the caller boundary by retrying without using first.
  const recovered = await f.call(f.bob, 'complete', { message: notice.id });
  assert.deepEqual(recovered, first);
  assert.ok(!(await f.inbox(f.bob)).some(item => item.id === notice.id));

  const flow = {
    version: 1,
    name: 'Acknowledgement conformance',
    agents: [{ id: 'a' }, { id: 'b' }],
    nodes: [
      {
        id: 'notice',
        type: 'message',
        agent: 'a',
        to: 'b',
        buffered: true,
        requiresAck: true,
      },
      {
        id: 'ack',
        type: 'ack',
        agent: 'b',
        after: ['notice'],
        acknowledges: ['notice'],
        receiptRecoveryDelay: 20,
      },
    ],
  };
  assert.deepEqual(
    replayRuntime(flow, {
      types: ['handoff', 'ack-receipt-lost', 'ack-reconciled'],
      transitions: [
        { type: 'handoff', task: 'notice', agent: 'a' },
        { type: 'ack-receipt-lost', task: 'ack', agent: 'b' },
        { type: 'ack-reconciled', task: 'ack', agent: 'b' },
      ],
    }),
    { match: true, status: 'complete', compared: 3 }
  );
});
