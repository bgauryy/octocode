import assert from 'node:assert/strict';
import test from 'node:test';
import {
  DIRECT_TOOL_DEFINITIONS,
  publishedRowSchema,
} from '@octocodeai/config/schema';
import { selectorValues, summarize } from './e2e/harness.mjs';
import {
  caseIds,
  validateLedger,
  ratingsCsv,
  invalidInput,
} from '../../../packages/octocode-benchmark/scripts/tool-ratings.mjs';

const binary = {
  version: 'octocode-mcp 20.4.0+abcdef',
  sha256: '1'.repeat(64),
};

function fixture() {
  const cases = caseIds.map(([tool, id]) => ({
    tool,
    id,
    checks: { private: { ok: true } },
    unverified: [],
    calls: [],
  }));
  const accepted = {};
  for (const d of DIRECT_TOOL_DEFINITIONS) {
    const tool = d.name;
    const { operation: operations, view: views } = selectorValues(
      publishedRowSchema(d)
    );
    accepted[tool] = { operations, views };
    const queries = Array.from(
      { length: Math.max(1, operations.length, views.length) },
      (_, i) => ({
        operation: operations[i],
        view: views[i],
        path: 'private',
      })
    );
    const group = tool.startsWith('graph') ? 'graph' : tool;
    cases
      .find(c => c.tool === group)
      .calls.push({
        tool,
        input: { queries },
        reply: { results: queries.map((_, index) => ({ index, data: {} })) },
        ...(group === 'graph' ? { channel: 'cli' } : { parity: true }),
      });
  }
  return {
    binary,
    tier: 'all',
    cases,
    accepted,
    summary: summarize(cases),
    providers: { recorded: 1, live: 0, denied: [], missing: [] },
    cleanup: { mcpExitedOnClose: true, warmServerDrained: true },
  };
}

test('ratings retain the graph group, count actual targets and compact UTF-8 bytes, and omit private data', () => {
  const ledger = fixture();
  const extra = ledger.cases.find(c => c.tool === 'localFetch').calls[0];
  ledger.cases.find(c => c.tool === 'security').calls.push(extra);
  ledger.summary = summarize(ledger.cases);
  const rows = validateLedger(ledger, binary);
  const listing = Object.keys(ledger.accepted)
    .filter(name => !name.startsWith('graph'))
    .map(name => ({ name, description: 'é' }));
  const rejected = new Map(Object.keys(ledger.accepted).map(tool => [tool, 3]));
  const csv = ratingsCsv(rows, listing, rejected);
  assert.equal(
    csv.trim().split('\n').length,
    Object.keys(ledger.accepted).length + 1
  );
  assert.doesNotMatch(csv, /private/);
  assert.match(csv, /graphQuery,graph-cli,Pass,1,graph,\d+,\d+,3,3,,/);
  const bytes = Buffer.byteLength(
    JSON.stringify(listing.find(t => t.name === 'localFetch'))
  );
  const { checks } = ledger.summary.rows.find(t => t.tool === 'localFetch');
  assert.ok(
    csv.includes(
      `localFetch,mcp,Pass,2,localFetch,${checks},${checks},3,3,${bytes},`
    )
  );
  assert.throws(() => ratingsCsv(rows, listing.slice(1), rejected));
  rejected.set('graphBuild', 2);
  assert.throws(() => ratingsCsv(rows, listing, rejected));
});

test('a wrong pin, incomplete offline coverage or stale summary cannot produce ratings', () => {
  const ledger = fixture();
  assert.throws(() =>
    validateLedger(ledger, { ...binary, sha256: '2'.repeat(64) })
  );
  for (const mutate of [
    l => {
      l.tier = 'local';
    },
    l => {
      l.providers.live++;
    },
    l => {
      l.cleanup.warmServerDrained = false;
    },
    l => {
      l.cases.pop();
    },
    l => {
      l.cases[0].checks.private.ok = false;
    },
    l => {
      l.cases[0].unverified.push('skipped');
    },
    l => {
      delete l.accepted.graphQuery;
    },
    l => {
      l.cases.find(c => c.tool === 'graph').calls.pop();
    },
    l => {
      l.accepted.ghSearchRepo.operations.pop();
    },
  ]) {
    const copy = structuredClone(ledger);
    mutate(copy);
    copy.summary = summarize(copy.cases);
    assert.throws(() => validateLedger(copy, binary));
  }
  ledger.summary.rows[0].calls++;
  assert.throws(() => validateLedger(ledger, binary));
});

test('a provider failure or an apparent success is not an input rejection', () => {
  const reply = { errorCode: 'invalidInput', errorClass: 'correctInput' };
  assert.equal(invalidInput(reply, true), true);
  assert.equal(invalidInput(reply, false), false);
  assert.equal(
    invalidInput({ ...reply, errorCode: 'unauthorized' }, true),
    false
  );
});
