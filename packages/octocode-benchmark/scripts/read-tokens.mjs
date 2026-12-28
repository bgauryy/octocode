// Offline. See HARNESS.md for the isolated tokenizer install.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { files, separate } from './read-benchmark.mjs';

const { values, positionals } = parseArgs({
  options: { local: { type: 'boolean' } },
  allowPositionals: true,
});
const [tokenizer, previous, current] = positionals;
if (positionals.length !== 3 || !current)
  throw Error(
    'Expected tokenizer, previous and current npm install directories'
  );
const load = createRequire(resolve(tokenizer, 'package.json'));
const { encode } = load('gpt-tokenizer/encoding/o200k_base');
const version = JSON.parse(
  readFileSync(resolve(tokenizer, 'node_modules/gpt-tokenizer/package.json'))
).version;
const hash = input => createHash('sha256').update(input).digest('hex');
const rows = [];
function measure(label, calls, planner = '') {
  const inputs = calls.map(call => JSON.stringify(call));
  const bytes = inputs.reduce((n, s) => n + Buffer.byteLength(s), 0);
  const tokens = inputs.reduce((n, s) => n + encode(s).length, 0);
  rows.push([
    label,
    calls.length,
    bytes,
    tokens,
    version,
    hash(inputs.join('\n')),
    planner,
  ]);
}

async function planned(label, dir, archive) {
  const path = resolve(
    dir,
    'node_modules/@octocodeai/octocode-mcp/skills/octocode-research/scripts/plan-reads.mjs'
  );
  const run = JSON.parse(
    readFileSync(
      join(
        import.meta.dirname,
        '../results/tool-efficiency',
        archive,
        'run.json'
      )
    )
  );
  const digest = hash(readFileSync(path));
  assert.equal(digest, run.sha256['plan-reads.mjs']);
  const { planReads } = await import(path);
  const calls = planReads({ files: structuredClone(files) });
  measure(label, calls, digest);
  return calls.flatMap(({ queries, ...shared }) =>
    queries.flatMap(({ ranges, ...row }) =>
      ranges.map(range => ({
        queries: [{ ...shared, ...row, ranges: [range] }],
      }))
    )
  );
}

measure('separate', separate);
const [before, after] = values.local
  ? ['latest', 'local-build']
  : ['swarm-54e41f1b498e/latest', 'latest'];
assert.deepEqual(await planned('previous', previous, before), separate);
assert.deepEqual(await planned('current', current, after), separate);
console.log(
  'plan,calls,bytes,o200kBaseTokens,gptTokenizerVersion,inputsSha256,plannerSha256'
);
for (const row of rows) console.log(row.join(','));
