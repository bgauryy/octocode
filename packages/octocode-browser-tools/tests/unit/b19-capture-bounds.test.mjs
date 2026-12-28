// B19: every phase of a capture waits for Chrome's answers no later than the caller's bound, and
// names what was still unanswered there. The fake page (fixtures/capture-session) answers every call except
// the one a test names, which it never answers (as a hung renderer does): before the bound, such
// a call held the capture until the 60 s CDP timeout. A capture must instead stop at its bound and
// report the gap: an unanswered setup call (shared-worker discovery), a shared worker whose
// attachment never answered, a source map that never loaded, an unanswered cleanup call.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import {
  PAGE,
  SCRIPT,
  SHARED,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const CEILING_MS = 400;
const BOUND_MS = 300;
// A fixed-window recipe returns within its window plus its bound; the test limit catches a hang.
const HANG = { timeout: 20000 };

const watch = (cdp, options = {}) =>
  monitor(cdp, {
    url: PAGE,
    monitorMs: CEILING_MS,
    waitUntil: 'load',
    ...options,
  });

test(
  'an unanswered setup call stops at the bound, is named, and the capture is not settled',
  HANG,
  async t => {
    const { observed, lines } = await captured(t, async dir => ({
      observed: await watch(
        session(dir, { silent: method => method === 'Target.getTargets' })
      ),
    }));
    // Discovery held setup to the bound: the capture ended there instead of at the CDP timeout.
    // Its cleanup then went out with no time left (discovery Chrome turned on is turned off too):
    // named as not awaited, by what spent the bound.
    assert.deepEqual(
      observed.unanswered.map(call => [call.phase, call.method]),
      [
        ['setup', 'Target.getTargets'],
        ['stop', 'Target.setDiscoverTargets'],
        ['stop', 'Target.setAutoAttach'],
      ]
    );
    const [setup, ...cleanup] = observed.unanswered;
    assert.ok(setup.waitedMs > 0 && setup.spentBy === undefined);
    for (const call of cleanup) {
      assert.equal(call.waitedMs, 0);
      assert.match(call.spentBy, /Target\.getTargets/);
    }
    assert.equal(observed.settled, false);
    assert.deepEqual(observed.summary.unanswered, observed.unanswered);
    assert.ok(
      lines.some(line =>
        line.startsWith(
          '[FINDING] CAPTURE_UNANSWERED phase=setup method=Target.getTargets '
        )
      ),
      lines.join('\n')
    );
  }
);

test(
  'a caller deadline bounds every monitor phase, setup included',
  HANG,
  async t => {
    const started = Date.now();
    const { observed } = await captured(t, async dir => ({
      observed: await watch(
        session(dir, { silent: method => method === 'Target.getTargets' }),
        // The check began earlier: its bound is already near, below monitorMs.
        { monitorMs: 60000, deadline: started + CEILING_MS }
      ),
    }));
    assert.deepEqual(
      observed.unanswered
        .filter(call => call.phase === 'setup')
        .map(call => call.method),
      ['Target.getTargets']
    );
    // The window ran to the caller's bound, not to monitorMs.
    assert.ok(
      observed.summary.actualMonitorMs < 60000,
      String(observed.summary.actualMonitorMs)
    );
  }
);

test('an unanswered cleanup call is named as a capture gap', HANG, async t => {
  const { observed, lines } = await captured(t, async dir => ({
    observed: await watch(
      session(dir, {
        silent: (method, params, sessionId) =>
          method === 'Target.setAutoAttach' &&
          params.autoAttach === false &&
          !sessionId,
      })
    ),
  }));
  // The cleanup call spent the bound: the page read after it is not sent, and is named too.
  assert.deepEqual(
    observed.unanswered.map(call => [call.phase, call.method, call.by]),
    [
      ['stop', 'Runtime.evaluate', 'capture'],
      ['stop', 'Target.setAutoAttach', 'relatedTargets'],
    ]
  );
  // Cleanup comes after the window: what the window saw stays settled.
  assert.equal(observed.settled, true);
  assert.ok(
    lines.some(line =>
      line.startsWith(
        '[FINDING] CAPTURE_UNANSWERED phase=stop method=Target.setAutoAttach '
      )
    ),
    lines.join('\n')
  );
});

test(
  'exception source maps load until the bound; one still loading is disclosed',
  HANG,
  async t => {
    const { observed, lines } = await captured(t, async dir => ({
      observed: await watch(
        session(dir, {
          exception: true,
          silent: method => method === 'Page.getFrameTree',
        })
      ),
    }));
    assert.deepEqual(observed.sourceMaps?.unresolved, [SCRIPT]);
    assert.deepEqual(observed.summary.sourceMaps, observed.sourceMaps);
    assert.ok(
      lines.some(line =>
        line.startsWith('[FINDING] SOURCEMAP_UNRESOLVED count=1 ')
      ),
      lines.join('\n')
    );
  }
);

/** Each standalone recipe, its bound option and the artifact whose coverage reports its gaps. */
const recipes = [
  {
    name: 'network-measure-check',
    env: { NET_WAIT_MS: '50', NET_TIMEOUT_MS: String(BOUND_MS) },
    coverage: dir =>
      JSON.parse(readFileSync(join(dir, 'network-measure.json'), 'utf8'))
        .coverage,
  },
  {
    name: 'network-events-check',
    env: {
      NETEVENTS_MS: '50',
      NETEVENTS_URL: PAGE,
      NETEVENTS_TIMEOUT_MS: String(BOUND_MS),
    },
    coverage: dir =>
      JSON.parse(
        readFileSync(join(dir, 'network-events-coverage.json'), 'utf8')
      ),
  },
  {
    name: 'network-body-har-fetch-check',
    env: { BODY_TIMEOUT_MS: String(BOUND_MS) },
    coverage: dir =>
      JSON.parse(readFileSync(join(dir, 'network-body.har'), 'utf8')).coverage,
  },
];

for (const recipe of recipes)
  test(
    `${recipe.name}: an unanswered shared-worker attach stops at the bound and is reported unobserved`,
    HANG,
    async t => {
      withEnv(t, recipe.env);
      const { run } = await import(
        `../../dist/engine/cdp-checks/${recipe.name}.mjs`
      );
      const { coverage, lines } = await captured(t, async dir => {
        await run(
          session(dir, {
            sharedWorker: true,
            silent: method => method === 'Target.attachToTarget',
          })
        );
        return { coverage: recipe.coverage(dir) };
      });
      assert.equal(coverage.boundMs, BOUND_MS);
      assert.deepEqual(
        coverage.unobserved.map(row => [row.type, row.url]),
        [['shared_worker', SHARED]]
      );
      assert.match(coverage.unobserved[0].reason, /Target\.attachToTarget/);
      assert.deepEqual(
        coverage.sharedWorkersNotCaptured.map(row => row.url),
        [SHARED]
      );
      assert.ok(
        lines.some(line =>
          line.startsWith(
            `[FINDING] UNOBSERVED_SOURCE type=shared_worker url=${SHARED} `
          )
        ),
        lines.join('\n')
      );
    }
  );

test(
  'dev-check: source maps wait no later than DEV_TIMEOUT_MS from the check start, and one still loading is listed',
  HANG,
  async t => {
    const timeoutMs = 400;
    withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(timeoutMs) });
    const { run } =
      await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
    const started = Date.now();
    const saved = {};
    let endedAt;
    await captured(t, async dir => {
      const cdp = devCheckSession(
        dir,
        { exception: true, silent: method => method === 'Page.getFrameTree' },
        saved
      );
      await run(cdp);
      endedAt = Date.now();
      return {};
    });
    const { report } = saved;
    assert.deepEqual(report.unresolvedSourceMaps, [SCRIPT]);
    assert.equal(report.counts.unresolvedSourceMaps, 1);
    // No wait of the check ran on past its bound (timers may fire a little late). The maps are
    // optional work, done after the core evidence: they spent the bound, yet the screenshot,
    // read before them, is kept.
    assert.ok(
      endedAt - started < timeoutMs * 1.5,
      `the check ended ${endedAt - started} ms after it started`
    );
    assert.ok(report.screenshot, JSON.stringify(report));
    assert.equal(report.screenshotSkipped, undefined);
  }
);
