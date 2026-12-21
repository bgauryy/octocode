import assert from 'node:assert/strict';
import test from 'node:test';
import { diagnose } from '../../../packages/octocode-benchmark/scripts/diagnostics.mjs';

const mcp = reply => ({
  type: 'mcp_tool_call',
  server: 'source',
  status: 'completed',
  tool: 'ghGetHistoryItem',
  result: { content: [{ text: JSON.stringify(reply) }] },
});

test('count result rows once, including nested and single-call errors', () => {
  const item = mcp({
    warnings: ['one', 'two'],
    results: [
      { status: 'error', data: { errorCode: 'notFound', error: 'private' } },
      { data: { errorCode: 'invalidInput' } },
      { status: 'empty', data: { warnings: ['three'] } },
      { status: 'outOfRange', data: { next: { restart: {} } } },
      { data: { body: 'error: private', jobs: [{ status: 'error' }] } },
    ],
  });
  const row = diagnose({
    ...item,
    arguments: { queries: Array.from({ length: 5 }, () => ({})) },
  });
  assert.equal(row.queries, 5);
  assert.equal(row.errors, 2);
  assert.equal(row.notFound, 1);
  assert.equal(row.empty, 1);
  assert.equal(row.outOfRange, 1);
  assert.equal(row.warnings, 3);
  assert.equal(
    diagnose(mcp({ shared: { warnings: ['a'] }, data: { warnings: ['b'] } }))
      .warnings,
    2
  );
  assert.equal(diagnose(mcp({ data: { warnings: ['a'] } })).hasData, false);
  assert.equal(row.continuation, 0);
  assert.equal(row.codes, 'invalidInput|notFound');
  const rejected = mcp({ errorCode: 'invalidInput', error: 'private' });
  rejected.result.isError = true;
  assert.equal(diagnose(rejected).errors, 1);
  assert.equal(diagnose(mcp({ data: { error: 'private' } })).errors, 1);
  assert.equal(diagnose({ ...item, result: null, status: 'failed' }).errors, 1);
});

test('separate unread pages from disclosed coverage gaps and optional follow-ups', () => {
  const row = diagnose(
    mcp({ data: { next: { log: {} } }, next: { input: {} } })
  );
  assert.equal(row.continuation, 1);
  assert.equal(row.followUps, 1);
  const hits = diagnose(
    mcp({
      results: [
        {
          data: {
            content: '1: found',
            matchNotFound: ['missing', 'other'],
            next: { readSpans: {}, readSpans2: {} },
          },
        },
      ],
    })
  );
  assert.equal(hits.missedMatches, 2);
  assert.equal(hits.empty, 0);
  assert.equal(hits.hasData, true);
  assert.equal(hits.followUps, 2);
  assert.equal(hits.continuation, 0);
  assert.equal(row.partial, 0);
  assert.equal(row.errors, 0);
  for (const reply of [
    { data: { coverage: { state: 'partial' } } },
    { data: { terminalLimit: { limit: 5 } } },
    { results: [{ data: { isPartial: true } }] },
    {
      results: [{ data: {} }],
      shared: { data: { partialReasons: ['private'] } },
    },
  ]) {
    const resumed = diagnose({
      ...mcp(reply),
      arguments: { cursor: 'private' },
    });
    assert.equal(resumed.cursor, 1);
    assert.equal(resumed.partial, 1);
    assert.equal(resumed.continuation, 0);
    assert.doesNotMatch(resumed.codes, /private/);
  }
});

test('shell output and exit status are independent observations', () => {
  const command = {
    type: 'command_execution',
    command: 'gh api repos/a/b | jq .',
    status: 'completed',
    exit_code: 0,
    aggregated_output: 'gh: Not Found (HTTP 404)\n',
  };
  const piped = diagnose(command);
  assert.equal(piped.cliErrorText, 1);
  assert.equal(piped.errors, 0);
  assert.equal(piped.notFound, 1);
  assert.equal(piped.queries, null);
  assert.equal(diagnose({ ...command, exit_code: 1 }).errors, 1);
  assert.equal(diagnose({ ...command, aggregated_output: ' \n' }).empty, 1);
  const data = diagnose({
    ...command,
    aggregated_output: 'const error = "é";',
  });
  for (const text of [
    'Invalid search query "test"',
    'invalid argument "merged" for "--state" flag',
    'unknown flag: --test',
    'Unknown JSON field: "path"',
  ]) {
    const rejected = diagnose({ ...command, aggregated_output: text });
    assert.equal(rejected.cliErrorText, 1);
    assert.equal(rejected.hasData, false);
  }
  assert.equal(data.cliErrorText, 0);
  assert.equal(data.bytes, Buffer.byteLength('const error = "é";'));
});

test('registry metadata counts as data but a failed npm lookup does not', () => {
  const npm = {
    type: 'command_execution',
    command: 'npm view example repository',
    status: 'completed',
    exit_code: 0,
    aggregated_output: 'git+https://github.com/owner/repo.git',
  };
  assert.equal(diagnose(npm).hasData, true);
  assert.equal(
    diagnose({ ...npm, aggregated_output: 'npm error E404' }).hasData,
    false
  );
});
