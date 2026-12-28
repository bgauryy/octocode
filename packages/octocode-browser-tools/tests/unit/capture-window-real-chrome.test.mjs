// On a reused tab Chrome replays the console and log entries of earlier loads when a check enables
// Runtime or Log. dev-check there must report the same errors as on a fresh tab, and list the
// replayed ones apart; a failed run step must not present them as its own.
import test from 'node:test';
import assert from 'node:assert/strict';
import { skip, withSite } from './tool-depth-fixture.mjs';

// A page that logs a console error, a 404 fetch and a CSP refusal on every load.
const noisy =
  '<!doctype html><title>noisy</title>' +
  `<meta http-equiv="Content-Security-Policy" content="img-src 'none'">` +
  '<img src="/blocked.png">' +
  `<script>console.error('noisy console error'); fetch('/missing.json');</script>`;
const routes = {
  '/noisy': { body: noisy },
  '/missing.json': { status: 404, body: 'missing' },
};

test(
  'dev-check on a reused tab counts what a fresh tab counts; earlier entries are listed apart',
  { skip, timeout: 180000 },
  async () => {
    await withSite(
      async ({ base, port, call, ok, read }) => {
        const url = `${base}/noisy`;
        // Load the noisy page in the tab twice, so Chrome holds a load's entries before the check.
        for (let load = 0; load < 2; load++)
          await ok('run', {
            connection: { port, targetUrl: base },
            plan: {
              steps: [
                { op: 'goto', url },
                { op: 'wait', ms: 500 },
              ],
            },
          });
        const options = { DEV_URL: url, DEV_WAIT_UNTIL: 'networkIdle' };
        const reusedReply = await ok('check', {
          recipe: 'dev-check',
          connection: { port, targetUrl: url },
          options,
        });
        const reportFile = reusedReply.files
          .map(f => (typeof f === 'string' ? f : f.path))
          .find(f => f.endsWith('dev-check.json'));
        assert.ok(reportFile, JSON.stringify(reusedReply.files));
        const reused = JSON.parse(read(reportFile));
        // No tab selector: dev-check loads the URL in a new tab.
        const fresh = (
          await ok('check', {
            recipe: 'dev-check',
            connection: { port },
            options,
          })
        ).data;

        assert.ok(fresh.counts.errors > 0, JSON.stringify(fresh.errors));
        assert.equal(fresh.counts.beforeWindow, 0);
        assert.equal(
          reused.counts.errors,
          fresh.counts.errors,
          JSON.stringify({ reused: reused.errors, fresh: fresh.errors })
        );
        assert.deepEqual(
          reused.errors.map(row => row.message).toSorted(),
          fresh.errors.map(row => row.message).toSorted()
        );
        assert.ok(reused.counts.beforeWindow > 0, JSON.stringify(reused));
        assert.equal(reused.beforeWindow.length, reused.counts.beforeWindow);
        const started = Date.parse(reused.errors[0].at);
        for (const row of reused.beforeWindow)
          assert.ok(Date.parse(row.at) <= started, JSON.stringify(row));
        assert.match(
          reusedReply.summary.join('\n'),
          new RegExp(` beforeWindow=${reused.counts.beforeWindow}\\b`)
        );

        // A run that logs nothing itself: its failure must not present the earlier load's errors as its own.
        const failed = await call('run', {
          connection: { port, targetUrl: url },
          plan: {
            steps: [{ op: 'wait', selector: '.never-appears', timeoutMs: 500 }],
          },
        });
        assert.ok(failed.refused, JSON.stringify(failed));
        const reply = JSON.parse(failed.refused);
        const diagnostics = reply.flow?.failure?.diagnostics ?? {};
        assert.equal(
          diagnostics.consoleErrors,
          undefined,
          JSON.stringify(diagnostics)
        );
        assert.equal(diagnostics.exceptions, undefined);
        // The earlier load's CSP refusal (a browser log entry) is still reported, apart.
        assert.ok(
          diagnostics.beforeWindow?.length > 0,
          JSON.stringify(diagnostics)
        );
      },
      { routes }
    );
  }
);
