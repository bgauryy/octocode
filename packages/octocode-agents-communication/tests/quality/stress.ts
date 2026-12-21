// Explicit workload sizes keep the default regression suite small.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { test } from 'node:test';
import { parseArgs } from 'node:util';
import { handoffs } from './handoffs.ts';

const { values } = parseArgs({ options: {
  pairs: { type: 'string' }, rounds: { type: 'string' },
  report: { type: 'string' }, baseline: { type: 'string' }, 'max-p95-ms': { type: 'string' },
} });
function count(key: 'pairs' | 'rounds') {
  const n = Number(values[key]);
  assert.ok(Number.isSafeInteger(n) && n > 0, `Supply a positive integer for --${key}`);
  return n;
}

const pairs = count('pairs'), rounds = count('rounds');
const max = values['max-p95-ms'] === undefined ? undefined : Number(values['max-p95-ms']);
if (max !== undefined) assert.ok(Number.isFinite(max) && max > 0, 'Expected a positive --max-p95-ms');
const baseline = values.baseline === undefined ? undefined : JSON.parse(readFileSync(values.baseline, 'utf8'));
if (baseline !== undefined) {
  for (const [key, value] of Object.entries({ platform: process.platform, arch: process.arch, node: process.version, pairs, rounds })) {
    assert.equal(baseline[key], value, `Incompatible baseline ${key}`);
  }
  assert.equal(baseline.completed, pairs * rounds);
  assert.ok(Number.isFinite(baseline.roundTripMs.p95) && Number.isFinite(baseline.perSecond));
}

test('MCP stress and persisted delivery audit', async t => {
  const result = await handoffs(t, pairs, rounds);
  t.diagnostic(JSON.stringify(result));
  if (values.report !== undefined) writeFileSync(values.report, `${JSON.stringify(result, null, 2)}\n`, { flag: 'wx' });
  if (baseline !== undefined) {
    t.diagnostic(JSON.stringify({
      p95DeltaMs: Number((result.roundTripMs.p95 - baseline.roundTripMs.p95).toFixed(2)),
      perSecondDelta: result.perSecond - baseline.perSecond,
    }));
  }
  if (max !== undefined) assert.ok(result.roundTripMs.p95 <= max, `Round trip p95 exceeds ${max} ms`);
});
