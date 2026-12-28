// A page with a dedicated worker, a shared worker and a cross-site iframe that starts its own
// worker. Chrome reports a worker's script on the page and its response on the worker, and an
// out-of-process iframe's document on the parent and its finish on the frame: dev-check must
// track each to completion (or report it apart) so networkIdle ends before the ceiling, settled
// unless a source (the shared worker Chrome attaches late) was unobserved.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { isAbsolute, join } from 'node:path';
import { skip, withSite } from './tool-depth-fixture.mjs';

const CEILING_MS = 15000;
const js = body => ({ body, contentType: 'text/javascript' });
const routes = {
  '/workers': {
    body:
      '<!doctype html><title>workers</title><body><script>' +
      "new Worker('/worker.js'); new SharedWorker('/shared.js');" +
      "const f = document.createElement('iframe');" +
      "f.src = location.href.replace('127.0.0.1', 'localhost').replace('/workers', '/inner');" +
      'document.body.append(f);</script></body>',
  },
  '/inner': {
    body: "<!doctype html><p>inner</p><script>fetch('/data.json?from=inner'); new Worker('/worker.js');</script>",
  },
  '/worker.js': js("fetch('/data.json?from=worker');"),
  '/shared.js': js("fetch('/data.json?from=shared');"),
  '/data.json': { body: '{"ok":true}', contentType: 'application/json' },
};

test(
  'dev-check networkIdle ends before the ceiling on a page with workers and a cross-site iframe',
  { skip, timeout: 180000 },
  async () => {
    await withSite(
      async ({ base, port, ok, cwd }) => {
        const reply = await ok('check', {
          recipe: 'dev-check',
          connection: { port },
          options: {
            DEV_URL: `${base}/workers`,
            DEV_WAIT_UNTIL: 'networkIdle',
            DEV_TIMEOUT_MS: CEILING_MS,
          },
        });
        const report = reply.data;
        // Chrome attaches the shared worker while it runs: the window is settled only when every
        // related source was observed throughout, and only that worker may be unobserved.
        const unobserved = report.unobserved ?? [];
        assert.equal(
          report.settled,
          !unobserved.length,
          JSON.stringify(report)
        );
        assert.ok(
          unobserved.every(row => new URL(row.url).pathname === '/shared.js'),
          JSON.stringify(unobserved)
        );
        assert.equal(report.pendingRequests, 0, JSON.stringify(report));
        assert.ok(report.monitoredMs < CEILING_MS, JSON.stringify(report));
        const harFile = report.artifacts.har;
        const har = JSON.parse(
          readFileSync(
            isAbsolute(harFile) ? harFile : join(cwd, harFile),
            'utf8'
          )
        );
        const entries = har.log.entries;
        const url = entry => new URL(entry.request.url).pathname;
        // The dedicated workers' scripts and the iframe document finished on their own sessions.
        for (const path of ['/worker.js', '/inner'])
          assert.ok(
            entries.some(
              entry =>
                url(entry) === path &&
                entry.response.status === 200 &&
                !entry['_pending']
            ),
            `${path}: ${JSON.stringify(entries.map(e => [url(e), e.response.status, e['_pending']]))}`
          );
        // Only a worker script whose target this capture does not observe is answered elsewhere.
        const apart = entries.filter(entry => entry['_answeredElsewhere']);
        assert.ok(
          apart.every(entry => url(entry) === '/shared.js'),
          JSON.stringify(apart.map(url))
        );
        assert.equal(
          report.answeredElsewhereRequests ?? 0,
          apart.length,
          JSON.stringify(report)
        );
      },
      { routes }
    );
  }
);
