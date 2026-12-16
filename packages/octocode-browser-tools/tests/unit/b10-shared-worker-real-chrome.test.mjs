// A page that starts a SharedWorker whose script fetches. Chrome does not auto-attach a shared
// worker to the page that started it, and a page connection cannot hold one paused while it
// attaches: dev-check attaches to the running worker. Every request the worker completed is then
// either in the HAR or named as missed, networkIdle stays unsettled while a captured worker
// request stalls, and settled is claimed only when the worker was observed from its start.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { isAbsolute, join } from 'node:path';
import { skip, withSite } from './tool-depth-fixture.mjs';

const CEILING_MS = 8000;
const js = body => ({ body, contentType: 'text/javascript' });

/** A loopback port that accepts connections and never answers: a request to it stays in flight. */
async function withStall(body) {
  const sockets = new Set();
  const server = createServer(socket => {
    sockets.add(socket);
    socket.on('error', () => {});
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    return await body(`http://127.0.0.1:${server.address().port}/stall`);
  } finally {
    for (const socket of sockets) socket.destroy();
    await new Promise(resolve => server.close(resolve));
  }
}

async function devCheck({ ok, base, port, cwd }) {
  const reply = await ok('check', {
    recipe: 'dev-check',
    connection: { port },
    options: {
      DEV_URL: `${base}/shared`,
      DEV_WAIT_UNTIL: 'networkIdle',
      DEV_TIMEOUT_MS: CEILING_MS,
    },
  });
  const report = reply.data;
  const read = file =>
    JSON.parse(readFileSync(isAbsolute(file) ? file : join(cwd, file), 'utf8'));
  const har = read(report.artifacts.har);
  const summary = read(report.artifacts.networkSummary);
  return { report, summary, entries: har.log.entries };
}

const show = value => JSON.stringify(value);
/** The worker's attachment as the capture's coverage reports it. */
const workerOf = (summary, script) =>
  summary.targetEvents.sharedWorkers.find(row => row.url.endsWith(script));
/** URLs the capture names as completed by the worker but missing from the HAR. */
const missedOf = (summary, script) =>
  summary.sharedWorkersNotCaptured.find(row => row.url.endsWith(script))
    ?.missed ?? [];

test(
  'dev-check attaches to a shared worker: each request it completed is captured or named',
  { skip, timeout: 180000 },
  async () => {
    const routes = {
      '/shared': {
        body: "<!doctype html><title>shared</title><script>new SharedWorker('/shared-fetch.js');</script>",
      },
      '/shared-fetch.js': js("fetch('/data.json?from=shared');"),
      '/data.json': { body: '{"ok":true}', contentType: 'application/json' },
    };
    await withSite(
      async site => {
        const { report, summary, entries } = await devCheck(site);
        const worker = workerOf(summary, '/shared-fetch.js');
        assert.equal(worker?.related, true, show(summary.targetEvents));
        assert.ok(worker.sessionId, show(worker));
        const url = `${site.base}/data.json?from=shared`;
        const captured = entries.filter(e => e.request.url === url);
        const missed = missedOf(summary, '/shared-fetch.js');
        // Exactly one of: recorded on the worker's session, or named as missed.
        assert.equal(
          captured.length + missed.filter(m => m === url).length,
          1,
          show({ captured, missed })
        );
        for (const entry of captured) {
          assert.equal(entry['_sessionId'], worker.sessionId);
          assert.equal(entry['_pending'], false);
        }
        // The worker's script is never left pending: it finished on the worker's session, or (when
        // it finished before Network was on there) it is reported apart.
        const script = entries.filter(e =>
          e.request.url.endsWith('/shared-fetch.js')
        );
        assert.equal(script.length, 1, show(entries));
        assert.equal(script[0]['_pending'], false, show(script));
        // The reply names what the summary names.
        assert.deepEqual(
          report.sharedWorkersNotCaptured ?? [],
          summary.sharedWorkersNotCaptured,
          show(report)
        );
        // Settled only when the worker was observed from its start: attached later, a request it
        // began before then and never finished would be invisible, so the worker is named instead.
        const named = (report.unobserved ?? []).some(row =>
          row.url.endsWith('/shared-fetch.js')
        );
        assert.equal(
          named,
          !worker.observedFromStart || worker.reason !== undefined,
          show({ worker, unobserved: report.unobserved })
        );
        assert.equal(report.settled, !named, show(report));
      },
      { routes }
    );
  }
);

test(
  'dev-check stays unsettled while a captured shared worker request stalls',
  { skip, timeout: 180000 },
  async () => {
    await withStall(async stall => {
      // The stall starts after the worker's first request completed: if that one is captured,
      // Network was on in the worker's session before the stall began.
      const routes = {
        '/shared': {
          body: "<!doctype html><title>shared</title><script>new SharedWorker('/shared-stall.js');</script>",
        },
        '/shared-stall.js': js(
          `fetch('/data.json').then(r => r.text()).then(() => fetch(${show(stall)})).catch(() => {});`
        ),
        '/data.json': { body: '{"ok":true}', contentType: 'application/json' },
      };
      await withSite(
        async site => {
          const { report, summary, entries } = await devCheck(site);
          const first = `${site.base}/data.json`;
          const missed = missedOf(summary, '/shared-stall.js');
          // Never settled: the stall is pending, or the worker is named as not observed throughout.
          assert.equal(report.settled, false, show(report));
          const gap = summary.sharedWorkersNotCaptured.find(row =>
            row.url.endsWith('/shared-stall.js')
          );
          if (missed.includes(first) || gap) {
            // Attached too late, or not checked by the bound: named, nothing claimed.
            assert.ok(
              (report.unobserved ?? []).some(row =>
                row.url.endsWith('/shared-stall.js')
              ),
              show(report)
            );
            return;
          }
          assert.ok(
            entries.some(e => e.request.url === first),
            show({ entries, missed })
          );
          const stalled = entries.filter(e => e.request.url === stall);
          assert.equal(stalled.length, 1, show(entries));
          assert.equal(stalled[0]['_pending'], true, show(stalled));
          assert.equal(report.settled, false, show(report));
          assert.ok(report.pendingRequests >= stalled.length, show(report));
        },
        { routes }
      );
    });
  }
);
