import { PassThrough } from 'node:stream';
import {
  runSession,
  sessionUsage,
} from '../../../packages/octocode-benchmark/scripts/session.mjs';
import {
  discoverySizes,
  requestUsage,
} from '../../../packages/octocode-benchmark/scripts/requests.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  measure,
  sessionEvidence,
  splitUsage,
} from '../../../packages/octocode-benchmark/scripts/metrics.mjs';
const read = {
  type: 'item.completed',
  item: {
    type: 'mcp_tool_call',
    server: 'source',
    tool: 'ghSearchCode',
    status: 'completed',
    result: { content: [{ text: '{"data":{"files":["é"]}}' }] },
  },
};
const denied = {
  ...read,
  item: { ...read.item, status: 'failed', result: null },
};
const answer = {
  type: 'item.completed',
  item: { type: 'agent_message', text: 'answer' },
};
const end = {
  type: 'turn.completed',
  usage: { input_tokens: 100, cached_input_tokens: 80, output_tokens: 7 },
};

test('cache accounting keeps partial evidence and counts rejected calls', () => {
  const result = measure([denied, read, answer, end], 'v20');
  assert.equal(result.uncached, 20);
  assert.equal(result.failed, 1);
  assert.equal(
    result.bytes,
    Buffer.byteLength(read.item.result.content[0].text)
  );
  assert.equal(result.writes, null);
  assert.equal(measure([denied, answer, end], 'v20').evidence, false);
  assert.throws(() => measure([read, answer], 'v20'), /complete turn/);
  assert.throws(() => measure([read, end], 'v20'), /answer/);
});
test('reported writes stay separate and invalid writes cannot qualify', () => {
  const usage = writes => ({
    ...end,
    usage: { ...end.usage, cache_write_input_tokens: writes },
  });
  const result = measure([read, answer, usage(9)], 'v20');
  assert.equal(result.writes, 9);
  assert.equal(
    result.uncached,
    end.usage.input_tokens - end.usage.cached_input_tokens
  );
  assert.throws(() => measure([read, answer, usage(-1)], 'v20'), /token/);
});
test('a transport success with a row error still counts against the arm', () => {
  const octo = {
    ...read,
    item: {
      ...read.item,
      tool: 'ghGetFileContent',
      result: { content: [{ text: '{"data":{"content":"x"}}' }] },
    },
  };
  const mixed = {
    ...octo,
    item: {
      ...octo.item,
      arguments: { queries: [{}, {}] },
      result: {
        content: [
          {
            text: JSON.stringify({
              results: [{ data: {} }, { status: 'error' }],
            }),
          },
        ],
      },
    },
  };
  const result = measure([octo, mixed, answer, end], 'v20');
  assert.equal(result.failed, 1);
  assert.equal(result.queries, 3);
});

test('CLI observation distinguishes evidence from possible access violations', () => {
  const shell = (command, code = 0) => ({
    type: 'item.completed',
    item: {
      type: 'command_execution',
      command,
      exit_code: code,
      status: code ? 'failed' : 'completed',
      aggregated_output: 'é',
    },
  });
  const gh = shell("/bin/zsh -lc 'gh api repos/owner/project --jq .id'");
  const npm = shell("/bin/zsh -lc 'npm view example@1.0.0 repository'");
  const trial = (...steps) => measure([...steps, answer, end], 'gh');
  const row = trial(
    npm,
    gh,
    shell('gh api repos/owner/project/contents/bad', 1)
  );
  assert.deepEqual(
    [row.calls, row.queries, row.failed, row.bytes, row.uncached],
    [3, null, 1, 6, 20]
  );
  assert.equal(trial(npm).evidence, false);
  const loop = shell('gh api repos/owner/project');
  loop.item.aggregated_output =
    "zsh:1: can't create temp file for here document: operation not permitted";
  const observed = trial(loop);
  assert.equal(observed.failed, 0);
  assert.equal(observed.actions[0].cliErrorText, 1);
  assert.equal(observed.evidence, false);
  assert.deepEqual(row.alerts, []);
  assert.ok(trial(gh, read).alerts.length);
  assert.ok(trial(gh, shell('octocode-mcp schema')).alerts.length);
  assert.ok(trial(gh, shell('curl https://example.com')).alerts.length);
  assert.ok(measure([gh, answer, end], 'v20').alerts.length);
});

test('request accounting separates startup from later reads and rejects leaked workspace instructions', () => {
  const usage = (input_tokens, cached_input_tokens) => ({
    input_tokens,
    cached_input_tokens,
    output_tokens: 0,
  });
  const request = (last, total) => ({
    type: 'event_msg',
    payload: {
      type: 'token_count',
      info: { last_token_usage: last, total_token_usage: total },
    },
  });
  const first = request(usage(40, 20), usage(40, 20));
  const last = request(usage(60, 60), usage(100, 80));
  assert.deepEqual(requestUsage([first, last]), [
    { input: 40, cached: 20, output: 0 },
    { input: 60, cached: 60, output: 0 },
  ]);
  assert.throws(() => requestUsage([last]), /incomplete/i);
  assert.throws(() => requestUsage([]), /missing/i);
  const leaked = {
    type: 'response_item',
    payload: {
      type: 'message',
      role: 'user',
      content: [{ text: '# AGENTS.md instructions for /workspace' }],
    },
  };
  assert.throws(() => requestUsage([leaked, first]), /workspace/i);
});

test('prefix counts must reconcile with observed turn usage', () => {
  const row = measure([read, answer, end], 'v20');
  const requests = [
    { input: 45, cached: 32, output: 3 },
    { input: 55, cached: 48, output: 4 },
  ];
  assert.deepEqual(splitUsage(row, requests), {
    requests: 2,
    firstInput: 45,
    firstCached: 32,
    firstFresh: 13,
    laterFresh: 7,
  });
  assert.throws(() => splitUsage(row, requests.slice(1)), /disagrees/);
  assert.throws(
    () => splitUsage({ ...row, cached: 61 }, requests),
    /disagrees/
  );
});

test('research use counts every action, even failed searches and local text processing', () => {
  const shell = (command, code = 0) => ({
    type: 'item.completed',
    item: {
      type: 'command_execution',
      command,
      exit_code: code,
      status: code ? 'failed' : 'completed',
      aggregated_output: 'data',
    },
  });
  const row = measure(
    [shell('gh api repos/o/r', 1), shell('jq .name'), answer, end],
    'gh'
  );
  assert.equal(row.calls, 2);
  assert.equal(row.evidence, false);
  assert.equal(row.uncached, 20);
  assert.equal(measure([answer, end], 'v20').evidence, false);
});

test('the benchmark rejects a different research model', () => {
  const turn = model => ({ type: 'turn_context', payload: { model } });
  const usage = { input_tokens: 10, cached_input_tokens: 4, output_tokens: 0 };
  const event = {
    type: 'event_msg',
    payload: {
      type: 'token_count',
      info: { last_token_usage: usage, total_token_usage: usage },
    },
  };
  const sol = 'gpt-6.2-sol',
    astra = 'gpt-6.3-astra';
  assert.throws(() => requestUsage([turn(astra), event], sol), /model/);
  assert.throws(
    () => requestUsage([turn(sol), turn(astra), event], sol),
    /model/
  );
  assert.throws(() => requestUsage([event], sol), /model/);
  assert.equal(requestUsage([turn(sol), event], sol).length, 1);
});

test('MCP usage separates query items, failed batches and identical successful reads', () => {
  const text = JSON.stringify({ data: { commitSha: 'abc' } });
  const call = queries => ({
    ...read,
    item: {
      ...read.item,
      tool: 'ghGetHistoryItem',
      arguments: { queries },
      result: { content: [{ text }] },
    },
  });
  const first = { owner: 'o', repo: 'r', number: 1 };
  const batch = call([first, { ...first, number: 2 }]);
  const retry = call([{ number: 1, repo: 'r', owner: 'o' }]);
  const failure = { ...batch, item: { ...batch.item, status: 'failed' } };
  const row = measure([failure, batch, retry, answer, end], 'v20');
  assert.deepEqual(row.byTool.ghGetHistoryItem, {
    calls: 3,
    queries: 5,
    failed: 1,
    repeated: 1,
    bytes: 3 * Buffer.byteLength(text),
  });
});

test('per-request cache counters must be possible even when totals reconcile', () => {
  assert.throws(
    () =>
      splitUsage({ input: 20, cached: 12 }, [
        { input: 10, cached: 0 },
        { input: 10, cached: 12 },
      ]),
    /request/i
  );
});

test('an empty or rejected MCP response is not live evidence even on transport success', () => {
  const observed = response =>
    measure(
      [
        {
          ...read,
          item: {
            ...read.item,
            tool: 'ghSearchCode',
            result: { content: [{ text: JSON.stringify(response) }] },
          },
        },
        answer,
        end,
      ],
      'v20'
    );
  assert.equal(observed({ results: [{ status: 'empty' }] }).evidence, false);
  assert.equal(
    observed({ data: { error: 'authorization declined' } }).failed,
    1
  );
  const mixed = observed({
    results: [
      { status: 'error', data: { errorCode: 'notFound' } },
      { data: { files: ['proof'] } },
    ],
  });
  assert.equal(mixed.evidence, true);
  assert.equal(mixed.failed, 1);
});

test('new request ledgers reconcile generated tokens as well as cache reads', () => {
  const usage = (input_tokens, cached_input_tokens, output_tokens) => ({
    input_tokens,
    cached_input_tokens,
    output_tokens,
  });
  const event = (last, total) => ({
    type: 'event_msg',
    payload: {
      type: 'token_count',
      info: { last_token_usage: last, total_token_usage: total },
    },
  });
  const first = event(usage(40, 10, 8), usage(40, 10, 8));
  const last = event(usage(60, 37, 4), usage(100, 47, 12));
  const requests = requestUsage([first, last]);
  assert.deepEqual(
    requests.map(r => r.output),
    [8, 4]
  );
  assert.throws(
    () => requestUsage([first, event(usage(60, 37, 4), usage(100, 47, 13))]),
    /history/i
  );
  assert.throws(
    () => splitUsage({ input: 100, cached: 47, output: 11 }, requests),
    /usage/i
  );
  assert.throws(
    () =>
      splitUsage({ input: 100, cached: 47, output: 12 }, [
        requests[0],
        { input: 60, cached: 37 },
      ]),
    /counter/i
  );
});

test('records only sizes of visible catalog lookups matched by call ID', () => {
  const call = (call_id, input) => ({
    type: 'response_item',
    payload: { type: 'custom_tool_call', name: 'exec', call_id, input },
  });
  const result = (call_id, output) => ({
    type: 'response_item',
    payload: { type: 'custom_tool_call_output', call_id, output },
  });
  const lookup = 'text(ALL_TOOLS.map(t => t.name))';
  assert.deepEqual(
    discoverySizes([
      call('a', lookup),
      call('b', 'text(123)'),
      result('b', 'ignore'),
      result('a', 'é😎'),
      call('c', lookup),
      result('c', [{ text: 'tw' }, { text: 'o' }]),
      call('d', lookup),
    ]),
    [2, 3, null]
  );
});

test('persistent session counts only new requests, including cache hits across turns', () => {
  const usage = sessionUsage();
  const counts = (inputTokens, cachedInputTokens, outputTokens) => ({
    inputTokens,
    cachedInputTokens,
    outputTokens,
  });
  const first = counts(120, 20, 10);
  usage.record({ total: first, last: first });
  assert.equal(usage.finish().uncached, 100);
  // A duplicate notification from the host can occur on a turn boundary.
  usage.record({ total: first, last: first });
  usage.record({ total: counts(320, 190, 18), last: counts(200, 170, 8) });
  const turn = usage.finish();
  assert.equal(turn.input, 200);
  assert.equal(turn.uncached, 30);
  assert.equal(turn.output, 8);
  assert.equal(turn.requests.length, 1);
  assert.throws(() => usage.finish(), /usage/i);
  assert.throws(() => usage.record({ total: first, last: first }), /history/i);
});

test('a question series opens one thread and saves each reply before the next question', async () => {
  const stdin = new PassThrough(),
    stdout = new PassThrough();
  const saved = new Map();
  const sent = [];
  const reply = data => stdout.write(`${JSON.stringify(data)}\n`);
  let opened = 0;
  stdin.on('data', chunk => {
    const { method, params, id } = JSON.parse(chunk);
    if (method === 'initialized') return;
    if (method === 'initialize') {
      reply({ id, result: {} });
      return;
    }
    if (method === 'thread/start') {
      opened++;
      reply({
        id,
        result: { model: params.model, thread: { id: 'same' } },
      });
      return;
    }
    assert.equal(method, 'turn/start');
    assert.equal(params.threadId, 'same');
    if (sent.length) assert.equal(saved.get('a.md'), 'answer a');
    const text = params.input[0].text;
    sent.push(text);
    reply({ id, result: { turn: { id } } });
    const usage = n => ({
      inputTokens: n * 10,
      cachedInputTokens: n * 8,
      outputTokens: n,
    });
    reply({
      method: 'thread/tokenUsage/updated',
      params: { tokenUsage: { last: usage(1), total: usage(sent.length) } },
    });
    reply({
      method: 'item/completed',
      params: {
        item: {
          type: 'mcpToolCall',
          server: 'source',
          tool: 'ghGetFileContent',
          status: 'completed',
          arguments: {
            queries: [
              { owner: 'private', repo: 'r', path: 'a', ref: 'a'.repeat(40) },
            ],
          },
          result: {
            content: [
              { text: JSON.stringify({ data: { content: '1:secret' } }) },
            ],
          },
        },
      },
    });
    reply({
      method: 'item/completed',
      params: {
        item: {
          type: 'agentMessage',
          phase: 'final_answer',
          text: `answer ${text}`,
        },
      },
    });
    reply({
      method: 'turn/completed',
      params: { turn: { id, status: 'completed' } },
    });
  });
  stdin.on('end', () => stdout.end());
  const result = await runSession({
    child: { stdin, stdout },
    role: 'v20',
    model: 'test',
    system: 'research',
    cwd: '.',
    questions: ['a', 'b'].map(text => ({ id: text, text })),
    elapsed: () => 0,
    log: () => {},
    save: (name, body) => saved.set(name, body),
  });
  assert.equal(opened, 1);
  assert.deepEqual(
    result.turns.map(row => [
      row.actions[0].duplicate,
      row.overlap.uniqueLines,
      row.overlap.overlappingLines,
    ]),
    [
      [0, 1, 0],
      [1, 0, 1],
    ]
  );
  assert.doesNotMatch(JSON.stringify(result), /private|secret/);
  assert.deepEqual(sent, ['a', 'b']);
  assert.equal(saved.get('b.md'), 'answer b');
  assert.deepEqual(
    result.turns.map(row => row.uncached),
    [2, 2]
  );
});

test('session evidence compares the same tool, scope, revision, page and successful output only', () => {
  const observe = sessionEvidence();
  const request = {
    queries: [{ owner: 'private', repo: 'secret', number: 1 }],
  };
  const first = {
    pullRequests: [{ headCommitSha: 'a'.repeat(40), body: 'private' }],
  };
  function call(args, data, expiresAt = 'today') {
    return {
      ...read.item,
      tool: 'ghGetHistoryItem',
      arguments: args,
      result: { content: [{ text: JSON.stringify({ data, expiresAt }) }] },
    };
  }
  const original = call(request, first);
  assert.equal(observe(original).duplicate, 0);
  const repeat = observe(
    call(
      { queries: [{ number: 1, repo: 'secret', owner: 'private' }] },
      first,
      'tomorrow'
    )
  );
  assert.equal(repeat.duplicate, 1);
  assert.equal(observe(original).duplicate, 1);
  assert.equal(
    observe(
      call(request, {
        pullRequests: [
          { ...first.pullRequests[0], headCommitSha: 'b'.repeat(40) },
        ],
      })
    ).duplicate,
    0
  );
  assert.equal(
    observe(call(request, { ...first, expiresAt: 'different evidence' }))
      .duplicate,
    0
  );
  assert.equal(
    observe(call({ ...request, responseChars: 500 }, first)).duplicate,
    0
  );
  assert.equal(observe(call({ cursor: 'a' }, first)).duplicate, 0);
  assert.equal(observe(call({ cursor: 'b' }, first)).duplicate, 0);
  assert.equal(sessionEvidence()(original).duplicate, 0);
  assert.doesNotMatch(JSON.stringify(repeat), /private|secret|today|tomorrow/);
  assert.equal(JSON.parse(original.result.content[0].text).expiresAt, 'today');
});

test('the same failed cursor or emitted retry can recover without duplicating evidence', () => {
  for (const cursor of ['same', 'different']) {
    const observe = sessionEvidence();
    const input = { cursor };
    const failure = {
      ...read.item,
      arguments: { cursor: 'same' },
      result: {
        content: [
          {
            text: JSON.stringify({
              results: [
                {
                  status: 'error',
                  data: {
                    httpStatus: 503,
                    errorCode: 'server',
                    next: { retry: { tool: read.item.tool, input } },
                  },
                },
              ],
            }),
          },
        ],
      },
    };
    assert.equal(observe(failure).errors, 1);
    const success = { ...read.item, arguments: input };
    const recovered = observe(success);
    assert.deepEqual([recovered.retry, recovered.duplicate], [1, 0]);
    const repeat = observe(success);
    assert.deepEqual([repeat.retry, repeat.duplicate], [0, 1]);
  }
});

test('shell retries require a failed action and duplicates require matching command and output', () => {
  const observe = sessionEvidence();
  const command = {
    type: 'command_execution',
    command: 'gh api private',
    status: 'completed',
    exit_code: 0,
    aggregated_output: 'secret',
  };
  assert.equal(observe({ ...command, exit_code: 1 }).errors, 1);
  const recovered = observe(command);
  assert.deepEqual([recovered.retry, recovered.duplicate], [1, 0]);
  assert.equal(observe(command).duplicate, 1);
  assert.equal(
    observe({ ...command, aggregated_output: 'changed' }).duplicate,
    0
  );
  assert.equal(observe({ ...command, command: 'gh api other' }).duplicate, 0);
  assert.doesNotMatch(JSON.stringify(recovered), /private|secret/);
});

test('an invalid response cannot interrupt measurement or become repeated evidence', () => {
  const observe = sessionEvidence();
  for (const text of ['null', '{"results":[null]}', 'invalid']) {
    const item = { ...read.item, result: { content: [{ text }] } };
    const observed = observe(item);
    assert.equal(observed.errors, 1);
    assert.equal(observed.duplicate, 0);
  }
});

test('a cursor counts as followed only for its issuing tool and exact input', () => {
  const observe = sessionEvidence();
  const input = { cursor: 'opaque' };
  const issue = {
    ...read.item,
    result: {
      content: [
        {
          text: JSON.stringify({
            data: { hits: ['x'] },
            next: { tool: read.item.tool, input },
          }),
        },
      ],
    },
  };
  assert.equal(observe(issue).continuation, 1);
  assert.equal(
    observe({ ...read.item, arguments: { cursor: 'different' } }).followed,
    0
  );
  assert.equal(observe({ ...read.item, arguments: input }).followed, 1);
  assert.equal(observe({ ...read.item, arguments: input }).followed, 0);
});
