import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  compareRequestReplay,
  replayRequestContexts,
} from '../src/request-replay.mjs';

import { replayScheduledRequests } from '../src/scheduled-replay.mjs';

const entry = process.env.TESTKIT_ENTRY;
if (!entry)
  throw new Error('TESTKIT_ENTRY must point to the built testkit index.js');
const { startGateway, referenceAdapter, mockMcp, script } = await import(entry);

async function capture(prompt) {
  const gateway = await startGateway({
    responder: script([
      {
        toolCalls: [
          { name: 'lookup', args: { key: 'first' } },
          { name: 'lookup', args: { key: 'second' } },
        ],
      },
      { text: 'done' },
    ]),
  });
  const docs = mockMcp({
    name: 'records',
    trace: gateway.trace,
    tools: [
      {
        name: 'lookup',
        description: 'Look up a record',
        inputSchema: {
          type: 'object',
          properties: { key: { type: 'string' } },
          required: ['key'],
        },
      },
    ],
  });
  try {
    const session = await referenceAdapter({
      trace: gateway.trace,
      mcp: [docs.client()],
    }).start({ gatewayUrl: gateway.url });
    try {
      await session.run(prompt);
      return gateway.trace.toJSON();
    } finally {
      await session.close();
    }
  } finally {
    await Promise.all([docs.close(), gateway.close()]);
  }
}

test('the real reference harness reruns exact full model requests with two tool results', async () => {
  const original = await capture('Look up the first and second records.');
  assert.equal(original.requests.length, 2);
  assert.equal(
    original.requests[1].messages.filter(message => message.role === 'tool')
      .length,
    2
  );
  const frames = [...replayRequestContexts(original)];
  assert.deepEqual(frames[1].messages, original.requests[1].messages);
  assert.deepEqual(frames[1].usage, original.requests[1].usage);
  assert.ok(frames[1].retainedPrefix > 0);
  assert.equal(frames[1].removed, 0);
  const schedule = replayScheduledRequests(
    {
      version: 1,
      name: 'Schedule reference harness capture',
      agents: [
        { id: 'provider' },
        { id: 'lead', offline: [{ from: 0, until: 25 }] },
      ],
      nodes: [
        {
          id: 'inbox',
          type: 'message',
          agent: 'provider',
          to: 'lead',
          buffered: true,
          duration: 1,
        },
        { id: 'first', type: 'llm', agent: 'lead', after: ['inbox'] },
        { id: 'second', type: 'llm', agent: 'lead', after: ['first'] },
      ],
    },
    original,
    original.requests.map((request, index) => ({
      task: index ? 'second' : 'first',
      agent: request.agent,
    })),
    { allowEstimated: true }
  );
  assert.equal(schedule.status, 'complete');
  assert.equal(schedule.scheduled[0].attempts[0].start, 25);
  assert.deepEqual(
    schedule.scheduled.map(frame => frame.attempts[0].input),
    original.requests.map(request => request.usage.promptTokens)
  );
  const rerun = await capture('Look up the first and second records.');
  assert.deepEqual(compareRequestReplay(original, rerun), {
    match: true,
    compared: 2,
  });
  const changed = await capture('Look up a different record.');
  const mismatch = compareRequestReplay(original, changed);
  assert.equal(mismatch.match, false);
  assert.equal(mismatch.index, 0);
  assert.equal(mismatch.field, 'messages');
});
