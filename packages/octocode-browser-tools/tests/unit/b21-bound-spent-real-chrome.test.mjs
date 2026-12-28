// B21 in Chrome: on a reused tab, Debugger.enable replays the scripts of the document the tab held.
// dev-check must wait for and list only the source maps of the document it checks: a map of the
// previous document whose server never answers is neither listed nor holds the check to its bound.
// And a map server of the checked document that never answers must not leave a row claiming Chrome
// did not answer a call it was never given time for.
import test from 'node:test';
import assert from 'node:assert/strict';
import { skip, withSite } from './tool-depth-fixture.mjs';

const TIMEOUT_MS = 4000;
const script = map => ({
  contentType: 'text/javascript',
  body: `console.log('loaded');\n//# sourceMappingURL=${map}\n`,
});
const routes = {
  '/old': {
    body: '<!doctype html><title>old</title><script src="/old.js"></script>',
  },
  '/old.js': script('/old.js.map'),
  '/old.js.map': { hang: true },
  '/new': {
    body: '<!doctype html><title>new</title><script src="/new.js"></script>',
  },
  '/new.js': script('/new.js.map'),
  '/new.js.map': { hang: true },
  '/plain': { body: '<!doctype html><title>plain</title>' },
};

/** Every row either had time for Chrome's answer, or names what spent the bound before it. */
const assertHonest = rows => {
  for (const row of rows ?? []) {
    assert.equal(typeof row.by, 'string', JSON.stringify(row));
    if (row.spentBy === undefined)
      assert.ok(row.waitedMs > 0, JSON.stringify(row));
    else assert.equal(row.waitedMs, 0, JSON.stringify(row));
  }
};

test(
  'dev-check on a reused tab: only the checked document’s source maps are waited for and listed',
  { skip, timeout: 180000 },
  async () => {
    await withSite(
      async ({ base, port, ok, read }) => {
        const devCheck = async (from, to) => {
          await ok('run', {
            connection: { port, targetUrl: base },
            plan: { steps: [{ op: 'goto', url: `${base}${from}` }] },
          });
          const reply = await ok('check', {
            recipe: 'dev-check',
            connection: { port, targetUrl: `${base}${from}` },
            options: {
              DEV_URL: `${base}${to}`,
              DEV_TIMEOUT_MS: String(TIMEOUT_MS),
            },
          });
          const file = reply.files
            .map(f => (typeof f === 'string' ? f : f.path))
            .find(f => f.endsWith('dev-check.json'));
          assert.ok(file, JSON.stringify(reply.files));
          return JSON.parse(read(file));
        };
        // The previous document's map never loads; the checked page has none.
        const plain = await devCheck('/old', '/plain');
        assert.equal(
          plain.unresolvedSourceMaps,
          undefined,
          JSON.stringify(plain)
        );
        assert.ok(plain.elapsedMs < TIMEOUT_MS, `${plain.elapsedMs} ms`);
        assertHonest(plain.unanswered);
        // The checked page's own map never loads: listed, and the rows stay honest.
        const mapped = await devCheck('/old', '/new');
        assert.deepEqual(
          mapped.unresolvedSourceMaps,
          [`${base}/new.js`],
          JSON.stringify(mapped)
        );
        assertHonest(mapped.unanswered);
      },
      { routes }
    );
  }
);
