import assert from 'node:assert/strict';
import { test } from 'node:test';
import { benchmarkReads } from '../../../packages/octocode-benchmark/scripts/read-benchmark.mjs';

const raw = Object.fromEntries(
  ['README.md', 'Cargo.toml'].map(path => [
    path,
    Array.from({ length: 15 }, (_, i) => `${path} café ${i}`),
  ])
);

function fixture(change = () => {}) {
  const inputs = [];
  async function invoke(input) {
    inputs.push(input);
    const results = input.queries.map(({ path, ranges }, index) => {
      const lines = [];
      for (const { startLine, endLine } of ranges) {
        if (lines.length) lines.push('--');
        for (let i = startLine; i <= endLine; i++)
          lines.push(`${i}:${raw[path][i - 1]}`);
      }
      return { index, data: { content: `${lines.join('\n')}\n` } };
    });
    change(results, inputs.length);
    return { reply: { results }, replyBytes: 123 };
  }
  return { invoke, inputs };
}

test('read benchmark checks prior lines but counts only measured calls and bytes', async () => {
  const { inputs, invoke } = fixture();
  const { separate, grouped } = await benchmarkReads(raw, invoke);
  assert.equal(inputs.length, 1 + 5 + 1);
  assert.equal(inputs.at(-1).queries.length, 2);
  for (const [result, calls] of [
    [separate, 5],
    [grouped, 1],
  ]) {
    assert.equal(result.calls, calls);
    assert.equal(result.replyBytes, calls * 123);
    assert.equal(result.returnedLines, 9);
    assert.equal(result.coveredLines, 11);
    assert.ok(!JSON.stringify(result).includes('café'));
  }
  assert.ok(grouped.inputBytes < separate.inputBytes);
});

test('read benchmark rejects bad prior evidence, incomplete, extra and incorrect new lines', async () => {
  for (const [at, modify] of [
    [
      1,
      row => {
        row.data.content = '';
      },
    ],
    [
      2,
      row => {
        row.data.content += row.data.content;
      },
    ],
    [
      7,
      row => {
        row.data.content = row.data.content.replace('café', 'cafe');
      },
    ],
    [
      7,
      row => {
        row.data.content = row.data.content.replace(/\n$/, ' \n');
      },
    ],
    [
      7,
      row => {
        row.data.next = { input: { cursor: 'later' } };
      },
    ],
    [
      7,
      row => {
        row.index = 1;
      },
    ],
  ]) {
    const { invoke } = fixture((rows, step) => {
      if (step === at) modify(rows[0]);
    });
    await assert.rejects(benchmarkReads(raw, invoke));
  }
});
