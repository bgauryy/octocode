import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  compareRequestReplay,
  replayRequestContexts,
} from '../src/request-replay.mjs';

const capture = {
  requests: [
    {
      agent: 'worker',
      span: 'read',
      messages: [
        { role: 'assistant', tool_calls: [{ id: 'a' }, { id: 'b' }] },
        { role: 'tool', tool_call_id: 'a', content: 'first' },
        { role: 'tool', tool_call_id: 'b', content: 'second' },
      ],
      tools: ['read'],
      raw: { temperature: 0, model: 'fixture' },
      usage: { promptTokens: 20, completionTokens: 3, estimated: false },
    },
  ],
};

test('request replay detects reordered tool results and ignores object key order', () => {
  const rerun = structuredClone(capture);
  rerun.requests[0].raw = { model: 'fixture', temperature: 0 };
  assert.deepEqual(compareRequestReplay(capture, rerun), {
    match: true,
    compared: 1,
  });
  const [calls, first, second] = rerun.requests[0].messages;
  rerun.requests[0].messages = [calls, second, first];
  const difference = compareRequestReplay(capture, rerun);
  assert.equal(difference.match, false);
  assert.equal(difference.field, 'messages');
  assert.ok(!JSON.stringify(difference).includes('second'));
});

test('request replay refuses truncated traces and checks usage provenance', () => {
  assert.throws(
    () => compareRequestReplay(capture, { ...capture, cut: true }),
    /uncut/
  );
  const rerun = structuredClone(capture);
  rerun.requests[0].usage.estimated = true;
  assert.equal(compareRequestReplay(capture, rerun).field, 'usage');
});

test('context replay reconstructs replacement history independently per session', () => {
  const prefix = { role: 'system', content: 'rules' };
  const initial = { role: 'user', content: 'first task' };
  const compact = { role: 'user', content: 'compacted checkpoint' };
  const trace = {
    requests: [
      { agent: 'lead', span: 'a', tools: [], messages: [prefix, initial] },
      { agent: 'lead', span: 'b', tools: [], messages: [prefix] },
      {
        agent: 'lead',
        span: 'a',
        tools: [],
        messages: [prefix, compact],
        usage: { promptTokens: 20, estimated: false },
      },
    ],
  };
  const frames = [...replayRequestContexts(trace)];
  assert.deepEqual(
    frames.map(f => [f.retainedPrefix, f.removed, f.added]),
    [
      [0, 0, 2],
      [0, 0, 1],
      [1, 1, 1],
    ]
  );
  assert.deepEqual(frames[2].messages, [prefix, compact]);
  assert.deepEqual(frames[2].usage, { promptTokens: 20, estimated: false });
  assert.equal(frames[0].usage, null);
  frames[2].messages[1].content = 'changed';
  assert.equal(trace.requests[2].messages[1].content, 'compacted checkpoint');
});
