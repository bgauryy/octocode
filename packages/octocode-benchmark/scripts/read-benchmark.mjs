// node packages/octocode-benchmark/scripts/read-benchmark.mjs --bin <octocode-mcp>
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { realpathSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { planReads } from '../../../skills/octocode-research/scripts/plan-reads.mjs';
import {
  mcpSession,
  sha256,
} from '../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';
import { evidence } from '../../../skills-dev/octocode-dev/scripts/e2e/mcp-evidence.mjs';

const tool = 'ghGetFileContent';
const source = {
  owner: 'BurntSushi',
  repo: 'ripgrep',
  ref: 'e50df40a1967708b9781486b1c017e48040bceb0',
};
export const files = [
  {
    path: 'README.md',
    want: [
      [3, 8],
      [15, 15],
    ],
    verified: [[5, 6]],
  },
  {
    path: 'Cargo.toml',
    want: [
      [2, 3],
      [6, 7],
    ],
  },
].map(file => ({
  ...file,
  owner: source.owner,
  repo: source.repo,
  commitSha: source.ref,
}));

const span = (path, startLine, endLine) => ({
  ...source,
  path,
  view: 'content',
  ranges: [{ startLine, endLine }],
});
// Independent baseline. Neither the expected lines nor the five inputs come
// from the planner under test.
export const separate = [
  span('README.md', 3, 4),
  span('README.md', 7, 8),
  span('README.md', 15, 15),
  span('Cargo.toml', 2, 3),
  span('Cargo.toml', 6, 7),
].map(query => ({ queries: [query] }));

function complete(value) {
  assert(value && !value.error && !value.next && !value.responsePagination);
}

function verify(raw, input, reply) {
  complete(reply);
  assert.equal(reply.results.length, input.queries.length);
  const { queries, ...shared } = input;
  const lines = [];
  for (const [index, query] of queries.entries()) {
    const row = reply.results[index];
    complete(row);
    complete(row.data);
    assert.equal(row.index, index);
    const { path, ranges, view, ...scope } = query;
    assert.deepEqual({ ...shared, ...scope }, source);
    assert.equal(view, 'content');
    assert.equal(row.data.commitSha ?? source.ref, source.ref);
    const expected = [];
    for (const { startLine, endLine } of ranges) {
      for (let i = startLine; i <= endLine; i++) {
        assert.equal(typeof raw[path][i - 1], 'string');
        expected.push(`${i}:${raw[path][i - 1]}`);
        lines.push(`${path}:${i}`);
      }
    }
    const actual = row.data.content
      .replace(/\n$/, '')
      .split('\n')
      .filter(s => s !== '--');
    assert.deepEqual(actual, expected, `GitHub line mismatch in ${path}`);
  }
  return lines;
}

export async function benchmarkReads(raw, invoke) {
  // Warm both sources and independently verify the two prior lines. The
  // Cargo.toml warm-up line lies outside the requested evidence.
  const warm = { queries: [span('README.md', 5, 6), span('Cargo.toml', 1, 1)] };
  const prior = verify(raw, warm, (await invoke(warm)).reply).slice(0, 2);
  const wanted = files
    .flatMap(({ path, want }) =>
      want.flatMap(([a, b]) =>
        Array.from({ length: b - a + 1 }, (_, i) => `${path}:${a + i}`)
      )
    )
    .sort();

  async function measure(calls) {
    const returned = [];
    let replyBytes = 0,
      inputBytes = 0,
      elapsedMs = 0;
    for (const input of calls) {
      inputBytes += Buffer.byteLength(JSON.stringify(input));
      const start = performance.now();
      const response = await invoke(input);
      elapsedMs += performance.now() - start;
      replyBytes += response.replyBytes;
      returned.push(...verify(raw, input, response.reply));
    }
    assert.deepEqual([...prior, ...returned].sort(), wanted);
    return {
      calls: calls.length,
      inputBytes,
      replyBytes,
      elapsedMs: +elapsedMs.toFixed(2),
      returnedLines: returned.length,
      coveredLines: wanted.length,
    };
  }
  return {
    separate: await measure(separate),
    grouped: await measure(planReads({ files })),
  };
}

async function run(bin) {
  const nativeSha256 = sha256(bin);
  const env = { ...process.env, OCTOCODE_STORAGE_MODE: 'memory' };
  const invoke = (cmd, args) =>
    execFileSync(cmd, args, {
      env,
      encoding: 'utf8',
      stdio: 'pipe',
    });
  const raw = {};
  for (const { path } of files) {
    raw[path] = invoke('gh', [
      'api',
      '--hostname',
      'github.com',
      `repos/${source.owner}/${source.repo}/contents/${path}?ref=${source.ref}`,
      '-H',
      'Accept: application/vnd.github.raw',
    ]).split('\n');
  }
  const cli = await benchmarkReads(raw, input => {
    const text = invoke(bin, [tool, JSON.stringify(input), '--json']);
    return { reply: JSON.parse(text), replyBytes: Buffer.byteLength(text) };
  });
  const session = await mcpSession(bin, { env });
  try {
    const mcp = await benchmarkReads(raw, async input => {
      const message = await session.request('tools/call', {
        name: tool,
        arguments: input,
      });
      assert(message.result && !message.result.isError);
      const text = message.result.content[0].text;
      return {
        reply: evidence(tool, JSON.parse(text), input),
        // The session returns parsed messages. Rebuild the compact JSON-RPC
        // envelope including its LF. Initialization is outside the measurement.
        replyBytes: Buffer.byteLength(JSON.stringify(message)) + 1,
      };
    });
    assert.equal(
      sha256(bin),
      nativeSha256,
      'Binary changed during measurement'
    );
    return {
      version: session.init.result.serverInfo.version,
      nativeSha256,
      source,
      cli,
      mcp,
    };
  } finally {
    await session.close();
  }
}

if (import.meta.main) {
  const { values } = parseArgs({ options: { bin: { type: 'string' } } });
  if (!values.bin) throw Error('Expected --bin <octocode-mcp>');
  console.log(JSON.stringify(await run(realpathSync(values.bin))));
}
