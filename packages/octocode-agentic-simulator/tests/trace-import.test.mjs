import { test } from 'node:test';
import assert from 'node:assert/strict';
import { inspectHarnessTrace } from '../src/trace-import.mjs';

test('trace inspection preserves usage provenance, request ordering, and tool-call pairing', () => {
  const trace = {
    requests: [
      {
        index: 0,
        agent: 'lead',
        span: 'main',
        model: 'fixture-model',
        bytes: 4096,
        messages: [
          { role: 'system', content: 'system prompt' },
          { role: 'user', content: 'start' },
          {
            role: 'assistant',
            tool_calls: [
              {
                id: 'call_read_01',
                type: 'function',
                function: { name: 'read', arguments: '{"path":"a"}' },
              },
            ],
          },
        ],
        usage: {
          promptTokens: 1000,
          cachedTokens: 0,
          completionTokens: 20,
          estimated: false,
        },
      },
      {
        index: 1,
        agent: 'lead',
        span: 'main',
        model: 'fixture-model',
        bytes: 4300,
        messages: [
          { role: 'system', content: 'system prompt' },
          { role: 'user', content: 'start' },
          {
            role: 'assistant',
            tool_calls: [
              {
                id: 'call_read_01',
                type: 'function',
                function: { name: 'read', arguments: '{"path":"a"}' },
              },
            ],
          },
          {
            role: 'tool',
            tool_call_id: 'call_read_01',
            name: 'read',
            content: 'result',
          },
        ],
        usage: {
          promptTokens: 1100,
          cachedTokens: 400,
          completionTokens: 8,
          estimated: true,
        },
      },
    ],
    events: [
      { seq: 0, kind: 'tool_exec', span: 'main', agent: 'lead', name: 'read' },
      {
        seq: 1,
        kind: 'compaction',
        span: 'main',
        agent: 'lead',
        data: { inferred: true, from: 14, to: 7 },
      },
      {
        seq: 2,
        kind: 'compaction',
        span: 'main',
        agent: 'lead',
        data: { from: 2560, to: 175 },
      },
    ],
    spans: [{ id: 'main', role: 'lead', reported: true }],
    probes: ['events', 'lineage'],
    cut: false,
  };
  const report = inspectHarnessTrace(trace);
  assert.equal(report.requests, 2);
  assert.equal(report.requestBytes, 8396);
  assert.equal(report.agents[0].requests, 2);
  assert.equal(report.tokenUsage.observedPromptTokens, 1000);
  assert.equal(report.tokenUsage.estimatedPromptTokens, 1100);
  assert.equal(report.tokenUsage.unknownRequests, 0);
  assert.equal(report.tokenUsage.observedCachedTokens, 0);
  assert.equal(report.tokenUsage.estimatedCachedTokens, 400);
  assert.equal(report.tokenUsage.unknownCacheRequests, 0);
  assert.equal(report.agents[0].observedCompletionTokens, 20);
  assert.equal(report.agents[0].estimatedCompletionTokens, 8);
  assert.equal(report.agents[0].estimatedCachedTokens, 400);
  assert.deepEqual(report.compactions, { explicit: 1, inferred: 1 });
  assert.deepEqual(report.toolProtocol.unmatchedCalls, []);
  assert.deepEqual(report.toolProtocol.unmatchedResults, []);
  assert.deepEqual(report.toolProtocol.duplicateCallIds, []);
});

test('trace inspection rejects malformed message arrays', () => {
  assert.throws(
    () =>
      inspectHarnessTrace({
        requests: [{ messages: [{ role: 'developer' }] }],
        events: [],
      }),
    /invalid role/
  );
});

test('tool-call pairing is scoped to an agent and checks request ordering and duplicates', () => {
  const report = inspectHarnessTrace({
    requests: [
      {
        span: 'span-a',
        agent: 'worker-a',
        messages: [
          {
            role: 'assistant',
            tool_calls: [{ id: 'shared' }, { id: 'dup' }, { id: 'dup' }],
          },
          { role: 'tool', tool_call_id: 'shared' },
        ],
      },
      {
        span: 'span-a',
        agent: 'worker-b',
        messages: [{ role: 'tool', tool_call_id: 'shared' }],
      },
      {
        span: 'span-a',
        agent: 'worker-a',
        messages: [
          { role: 'tool', tool_call_id: 'late' },
          { role: 'assistant', tool_calls: [{ id: 'late' }] },
        ],
      },
    ],
    events: [],
  });
  assert.deepEqual(report.toolProtocol.duplicateCallIds, [
    { span: 'span-a', agent: 'worker-a', id: 'dup' },
  ]);
  assert.deepEqual(report.toolProtocol.outOfOrderResults, [
    { span: 'span-a', agent: 'worker-b', id: 'shared' },
    { span: 'span-a', agent: 'worker-a', id: 'late' },
  ]);
  assert.deepEqual(report.toolProtocol.unmatchedResults, [
    { span: 'span-a', agent: 'worker-b', id: 'shared' },
  ]);
});

test('earlier valid history cannot hide a reversed pair in a later snapshot', () => {
  const call = { role: 'assistant', tool_calls: [{ id: 'same' }] };
  const result = { role: 'tool', tool_call_id: 'same' };
  const report = inspectHarnessTrace({
    requests: [{ messages: [call, result] }, { messages: [result, call] }],
    events: [],
  });
  assert.deepEqual(report.toolProtocol.outOfOrderResults, [
    { span: '', agent: '', id: 'same' },
  ]);
});

test('rejects calls forged under a non-assistant role and tool results without IDs', () => {
  for (const message of [
    { role: 'user', tool_calls: [{ id: 'call' }] },
    { role: 'tool' },
    { role: 'tool', tool_call_id: '' },
  ]) {
    assert.throws(
      () =>
        inspectHarnessTrace({
          requests: [{ messages: [message] }],
          events: [],
        }),
      /tool call|tool result/i
    );
  }
});

test('invalid usage is unknown at both agent and fleet levels', () => {
  const report = inspectHarnessTrace({
    events: [],
    requests: [
      { messages: [], usage: { promptTokens: 10, estimated: false } },
      {
        messages: [],
        usage: { promptTokens: -1, completionTokens: 5, estimated: false },
      },
    ],
  });
  assert.equal(report.agents[0].observedPromptTokens, 0);
  assert.equal(report.agents[0].unknownUsage, 2);
  assert.equal(report.tokenUsage.unknownRequests, 2);
});
