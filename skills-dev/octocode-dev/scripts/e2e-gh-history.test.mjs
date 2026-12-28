import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ghHistoryCases } from './e2e/gh-history.mjs';

const [, , checkAlerts] = ghHistoryCases.find(([, id]) =>
  id.includes('codeScanningAlert')
);

const rows = (...numbers) => numbers.map(number => ({ number }));
const next = { tool: 'ghSearchHistory', input: { cursor: 'opaque' } };
const first = {
  status: 200,
  head: 'Link: <https://api.github.com/page>; rel="next"',
  body: rows(3, 2),
};
const denied = { status: 403, head: '', body: { message: 'Forbidden' } };

async function exercise({
  truth = first,
  refusal = denied,
  pages,
  readError,
} = {}) {
  const failures = [];
  const unverified = [];
  const walks = [];
  const run = {
    check(name, ok) {
      if (!ok) failures.push(name);
      return Boolean(ok);
    },
    unverified(name) {
      unverified.push(name);
    },
    async pages(tool, { queries: [query] }) {
      walks.push(query.operation);
      return pages;
    },
    async call(tool, { queries: [query] }) {
      if (query.filters && truth.status === 200) return pages[0];
      const reason = (query.filters ? truth : refusal).body?.message;
      return {
        error: `${query.owner}/${query.repo} unknown, not zero. ${reason === 'Forbidden' ? 'security_events' : reason}`,
      };
    },
  };
  await checkAlerts(run, {
    inspect: endpoint => (endpoint.includes('state=open') ? truth : refusal),
    read(endpoint, options) {
      assert.deepEqual(options, { paginate: true });
      if (readError) throw readError;
      return rows(3, 2, 1);
    },
  });
  return { failures, unverified, walks };
}

test('alerts reject failed or throttled oracles without assuming missing access', async () => {
  for (const truth of [
    { status: 0 },
    { status: 500 },
    { status: 429 },
    { status: 403, head: 'X-RateLimit-Remaining: 0' },
    { status: 403, head: 'Retry-After: 1' },
    { status: 403, body: { message: 'secondary rate limit' } },
    { status: 200, body: {} },
  ]) {
    const { failures, unverified } = await exercise({ truth, refusal: truth });
    assert.equal(failures.length, 3);
    assert.deepEqual(unverified, []);
    assert.ok(failures.every(name => !name.includes('security_events')));
  }
});

test('alerts distinguish an access refusal from a disabled repository feature', async () => {
  for (const truth of [
    denied,
    { ...denied, status: 404 },
    {
      ...denied,
      body: { message: 'Code scanning is not enabled for this repository.' },
    },
  ]) {
    const result = await exercise({ truth, refusal: truth });
    assert.deepEqual(result.failures, []);
    assert.equal(result.unverified.length, 2);
  }
});

test('alerts walk both listings in order and reject missing, repeated or failed pages', async () => {
  const page = { alerts: first.body, next };
  const { failures, walks } = await exercise({
    pages: [page, { alerts: rows(1) }],
  });
  assert.deepEqual(failures, []);
  assert.deepEqual(walks, ['codeScanningAlert', 'dependabotAlert']);
  for (const end of [
    { alerts: [] },
    { alerts: rows(2, 1) },
    { alerts: rows(1), error: 'failed' },
  ]) {
    assert.equal((await exercise({ pages: [page, end] })).failures.length, 2);
  }
});

test('first-page alert recordings still verify the continuation without new requests', async () => {
  const page = { alerts: first.body, next };
  const replay = pages =>
    exercise({
      readError: new Error('gh api failed: not on the tape: gh api alerts'),
      pages,
    });
  const { failures, walks } = await replay([page]);
  assert.deepEqual(failures, []);
  assert.deepEqual(walks, []);
  assert.equal((await replay([{ alerts: first.body }])).failures.length, 2);
  await assert.rejects(
    exercise({ readError: new Error('HTTP 503'), pages: [page] }),
    /HTTP 503/
  );
});
