// B23: found by the round-6 retest.
// - L1: network-body-har-fetch-check kept sending setup after the bound was spent (Page.navigate
//   with a 1 ms timeout) and failed with a CDP timeout, printing no unanswered rows. It stops
//   setup like the other captures: nothing sent after the bound, settled false, the row printed.
// - L2: when the CDP connection closed mid-capture, network-measure-check and
//   network-body-har-fetch-check failed with "Session already closed" and printed one
//   TARGET_EVENT_COVERAGE_UNAVAILABLE row per cleanup call. A capture now keeps what it captured
//   and names the closure once (CAPTURE_CONNECTION_CLOSED, with the phase it closed in); no call
//   that failed only because the connection was gone gets a row of its own.
// - L3: dev-check's screenshot step polled document.readyState for about 5 s after
//   DEV_TIMEOUT_MS was spent. It is bounded by the time left, and skipped with a stated reason
//   when none is left.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  PAGE,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const WINDOW_MS = 50;
const BOUND_MS = 300;
// Chrome takes this long to answer: a call sent when the bound is spent cannot be answered.
const LATENCY_MS = 5;
const HANG = { timeout: 20000 };
// Timers may fire a little late: a bound holds when the run ends before 1.5 times it.
const within = (elapsed, bound) => elapsed < bound * 1.5;
const json = (dir, name) => JSON.parse(readFileSync(join(dir, name), 'utf8'));
/** network-body-har-fetch-check waits at least this long for bodies in live mode. */
const BODY_WINDOW_MS = 500;

const recipes = [
  {
    name: 'network-events-check',
    windowMs: WINDOW_MS,
    env: {
      NETEVENTS_MS: String(WINDOW_MS),
      NETEVENTS_URL: PAGE,
      NETEVENTS_TIMEOUT_MS: String(BOUND_MS),
    },
    read: dir => {
      const coverage = json(dir, 'network-events-coverage.json');
      return { coverage, captured: coverage.observedEvents };
    },
  },
  {
    name: 'network-measure-check',
    windowMs: WINDOW_MS,
    env: {
      MEASURE_URL: PAGE,
      NET_WAIT_MS: String(WINDOW_MS),
      NET_TIMEOUT_MS: String(BOUND_MS),
    },
    read: dir => {
      const summary = json(dir, 'network-measure.json');
      return { coverage: summary.coverage, captured: summary.counts.requests };
    },
  },
  {
    name: 'network-body-har-fetch-check',
    windowMs: BODY_WINDOW_MS,
    env: {
      BODY_URL: PAGE,
      BODY_WAIT_MS: String(BODY_WINDOW_MS),
      BODY_TIMEOUT_MS: String(BOUND_MS),
    },
    read: dir => {
      const har = json(dir, 'network-body.har');
      return { coverage: har.coverage, captured: har.log.entries.length };
    },
  },
];

/** Runs `recipe` on the fake page; resolves its coverage, what it captured, stdout and timing. */
async function runRecipe(t, recipe, options) {
  withEnv(t, recipe.env);
  const { run } = await import(
    `../../dist/engine/cdp-checks/${recipe.name}.mjs`
  );
  const started = Date.now();
  let cdp;
  const result = await captured(t, async dir => {
    cdp = session(dir, { latencyMs: LATENCY_MS, ...options });
    await run(cdp);
    return recipe.read(dir);
  });
  return { ...result, cdp, elapsed: Date.now() - started };
}

test(
  'L1: network-body-har-fetch-check stops setup at the bound: nothing is sent after it, and the unanswered call is printed',
  HANG,
  async t => {
    const recipe = recipes[2];
    const { coverage, lines, cdp, elapsed } = await runRecipe(t, recipe, {
      silent: method => method === 'Target.getTargets',
    });
    assert.ok(!cdp.sent.includes('Page.navigate'), cdp.sent.join(' '));
    assert.equal(coverage.settled, false);
    assert.ok(
      coverage.unanswered.some(
        row => row.phase === 'setup' && row.method === 'Target.getTargets'
      ),
      JSON.stringify(coverage.unanswered)
    );
    assert.ok(
      lines.some(line =>
        line.startsWith(
          '[FINDING] CAPTURE_UNANSWERED phase=setup method=Target.getTargets '
        )
      ),
      lines.join('\n')
    );
    // Like every capture, its bound is the window plus BODY_TIMEOUT_MS from its start.
    assert.ok(within(elapsed, recipe.windowMs + BOUND_MS), `${elapsed} ms`);
  }
);

/** The root auto-attach that starts related-target observation. */
const rootAutoAttach = (method, params, sessionId) =>
  method === 'Target.setAutoAttach' && params.autoAttach === true && !sessionId;
const closes = [
  {
    at: 'Network.enable',
    phase: 'setup',
    options: { closeOn: method => method === 'Network.enable' },
  },
  {
    at: 'Target.setAutoAttach',
    phase: 'setup',
    options: { closeOn: rootAutoAttach },
  },
  {
    at: 'Page.navigate',
    phase: 'setup',
    options: { closeOn: method => method === 'Page.navigate' },
  },
  { at: 'the page load', phase: 'window', options: { closeAfterLoad: true } },
];

/**
 * The invariant: the closure is named once, with its phase, and no other line or row reports a
 * call that failed only because the connection was gone.
 */
function assertClosedOnce(coverage, lines, phase) {
  const rows = lines.filter(line =>
    line.startsWith('[FINDING] CAPTURE_CONNECTION_CLOSED ')
  );
  assert.equal(rows.length, 1, lines.join('\n'));
  assert.match(rows[0], new RegExp(` phase=${phase} `));
  assert.equal(
    lines.filter(line => /Session (already )?closed/.test(line)).length,
    1,
    lines.join('\n')
  );
  assert.equal(coverage.connectionClosed?.phase, phase);
  assert.equal(coverage.settled, false);
  assert.deepEqual(coverage.unanswered, []);
}

for (const recipe of recipes)
  for (const { at, phase, options } of closes)
    test(
      `L2: ${recipe.name} keeps what it captured and names the connection closing at ${at} once (${phase})`,
      HANG,
      async t => {
        const result = await runRecipe(t, recipe, options);
        assertClosedOnce(result.coverage, result.lines, phase);
        // The page loaded before the connection closed in the window: its requests are kept.
        if (phase === 'window') assert.ok(result.captured > 0);
        assert.ok(
          within(result.elapsed, recipe.windowMs + BOUND_MS),
          `${result.elapsed} ms`
        );
      }
    );

/** Runs dev-check against the fake page; resolves its report, stdout lines and how long it ran. */
async function devCheck(t, options) {
  withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(BOUND_MS) });
  const { run } =
    await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
  const started = Date.now();
  const saved = {};
  let cdp;
  const { lines } = await captured(t, async dir => {
    cdp = devCheckSession(dir, { latencyMs: LATENCY_MS, ...options }, saved);
    await run(cdp);
    return {};
  });
  return { report: saved.report, lines, cdp, elapsed: Date.now() - started };
}

test(
  'L3: dev-check whose page never loads ends by DEV_TIMEOUT_MS and says why there is no screenshot',
  HANG,
  async t => {
    const { report, lines, cdp, elapsed } = await devCheck(t, {
      load: false,
    });
    assert.ok(within(elapsed, BOUND_MS), `${elapsed} ms`);
    assert.equal(report.settled, false);
    assert.equal(report.screenshot, null);
    assert.ok(!cdp.sent.includes('Page.captureScreenshot'), cdp.sent.join(' '));
    assert.match(report.screenshotSkipped, /DEV_TIMEOUT_MS/);
    assert.ok(
      lines.some(line =>
        line.startsWith('[FINDING] DEV_CHECK_SCREENSHOT_SKIPPED ')
      ),
      lines.join('\n')
    );
  }
);

test(
  'L2: dev-check keeps what it captured when the connection closes in the window, and names it once',
  HANG,
  async t => {
    const { report, lines, elapsed } = await devCheck(t, {
      closeAfterLoad: true,
    });
    assertClosedOnce(
      { ...report, unanswered: report.unanswered ?? [] },
      lines,
      'window'
    );
    assert.ok(report.counts.requests > 0);
    assert.match(report.screenshotSkipped, /closed/);
    assert.ok(within(elapsed, BOUND_MS), `${elapsed} ms`);
  }
);

test(
  'L2: dev-check whose connection closes in setup says so, names it once, and reads nothing',
  HANG,
  async t => {
    const { report, lines, cdp } = await devCheck(t, {
      closeOn: method => method === 'Network.enable',
    });
    assertClosedOnce(
      { ...report, unanswered: report.unanswered ?? [] },
      lines,
      'setup'
    );
    assert.match(report.setupUnfinished, /connection closed/);
    assert.ok(!cdp.sent.includes('Runtime.evaluate'), cdp.sent.join(' '));
  }
);
