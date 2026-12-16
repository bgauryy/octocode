// B20: a setup call Chrome never answers degrades a capture instead of failing it. Before, one
// unanswered setup call used the whole bound and the next call then failed with a CDP timeout, so
// network-events, network-measure-check and dev-check replied with a failure (and, found by the
// round-6 retest, network-body-har-fetch-check still did: L1). A capture whose
// bound is spent in setup returns what it has, is not settled, names the call in `unanswered`
// (phase setup) and prints the matching CAPTURE_UNANSWERED finding. Also: an unanswered WebMCP
// setup call is named (it does not change network settlement), dev-check lists a script whose map
// never loaded once on a reused tab, and standalone live-har-monitor keeps window + bound.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  PAGE,
  SCRIPT,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const WINDOW_MS = 50;
const BOUND_MS = 300;
/** network-body-har-fetch-check waits at least this long for bodies in live mode. */
const BODY_WINDOW_MS = 500;
// Chrome takes this long to answer: a call sent when the bound is spent cannot be answered.
const LATENCY_MS = 5;
const HANG = { timeout: 20000 };
// Timers may fire a little late: a bound holds when the run ends before 1.5 times it.
const within = (elapsed, bound) => elapsed < bound * 1.5;

/** The root auto-attach that starts related-target observation. */
const rootAutoAttach = (method, params, sessionId) =>
  method === 'Target.setAutoAttach' && params.autoAttach === true && !sessionId;
const only = name => method => method === name;

const assertUnanswered = (rows, lines, method) => {
  assert.ok(
    rows.some(row => row.phase === 'setup' && row.method === method),
    JSON.stringify(rows)
  );
  assert.ok(
    lines.some(line =>
      line.startsWith(
        `[FINDING] CAPTURE_UNANSWERED phase=setup method=${method} `
      )
    ),
    lines.join('\n')
  );
};

const recipes = [
  {
    name: 'network-events-check',
    env: {
      NETEVENTS_MS: String(WINDOW_MS),
      NETEVENTS_URL: PAGE,
      NETEVENTS_TIMEOUT_MS: String(BOUND_MS),
    },
    coverage: dir =>
      JSON.parse(
        readFileSync(join(dir, 'network-events-coverage.json'), 'utf8')
      ),
    stalls: [
      { method: 'Network.enable', silent: only('Network.enable') },
      { method: 'Target.setAutoAttach', silent: rootAutoAttach },
      { method: 'Page.enable', silent: only('Page.enable') },
      { method: 'Page.navigate', silent: only('Page.navigate') },
    ],
  },
  {
    name: 'network-measure-check',
    env: {
      NET_WAIT_MS: String(WINDOW_MS),
      NET_TIMEOUT_MS: String(BOUND_MS),
    },
    coverage: dir =>
      JSON.parse(readFileSync(join(dir, 'network-measure.json'), 'utf8'))
        .coverage,
    stalls: [
      { method: 'Runtime.enable', silent: only('Runtime.enable') },
      { method: 'Network.enable', silent: only('Network.enable') },
      { method: 'Target.setAutoAttach', silent: rootAutoAttach },
      { method: 'Page.navigate', silent: only('Page.navigate') },
    ],
  },
  {
    name: 'network-body-har-fetch-check',
    env: {
      BODY_URL: PAGE,
      BODY_WAIT_MS: String(BODY_WINDOW_MS),
      BODY_TIMEOUT_MS: String(BOUND_MS),
    },
    windowMs: BODY_WINDOW_MS,
    coverage: dir =>
      JSON.parse(readFileSync(join(dir, 'network-body.har'), 'utf8')).coverage,
    stalls: [
      { method: 'Runtime.enable', silent: only('Runtime.enable') },
      { method: 'Network.enable', silent: only('Network.enable') },
      { method: 'Page.enable', silent: only('Page.enable') },
      { method: 'Target.setAutoAttach', silent: rootAutoAttach },
      { method: 'Page.navigate', silent: only('Page.navigate') },
    ],
  },
];

for (const recipe of recipes)
  for (const { method, silent } of recipe.stalls)
    test(
      `${recipe.name}: an unanswered ${method} spends the bound in setup and is reported, not thrown`,
      HANG,
      async t => {
        withEnv(t, recipe.env);
        const { run } = await import(
          `../../dist/engine/cdp-checks/${recipe.name}.mjs`
        );
        const started = Date.now();
        const { coverage, lines } = await captured(t, async dir => {
          await run(session(dir, { silent, latencyMs: LATENCY_MS }));
          return { coverage: recipe.coverage(dir) };
        });
        assert.equal(coverage.settled, false);
        assertUnanswered(coverage.unanswered, lines, method);
        assert.ok(
          within(
            Date.now() - started,
            (recipe.windowMs ?? WINDOW_MS) + BOUND_MS
          ),
          `${Date.now() - started} ms`
        );
      }
    );

const DEV_TIMEOUT_MS = 700;

/** Runs dev-check against the fake page; resolves its report, stdout lines and how long it ran. */
async function devCheck(t, options) {
  withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(DEV_TIMEOUT_MS) });
  const { run } =
    await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
  const started = Date.now();
  const saved = {};
  let endedAt;
  const { lines } = await captured(t, async dir => {
    const cdp = devCheckSession(
      dir,
      { latencyMs: LATENCY_MS, ...options },
      saved
    );
    await run(cdp);
    endedAt = Date.now();
    return {};
  });
  return { report: saved.report, lines, waitedMs: endedAt - started };
}

for (const { method, silent } of [
  { method: 'Debugger.enable', silent: only('Debugger.enable') },
  { method: 'Runtime.enable', silent: only('Runtime.enable') },
  { method: 'Network.enable', silent: only('Network.enable') },
  { method: 'Log.enable', silent: only('Log.enable') },
  { method: 'Page.enable', silent: only('Page.enable') },
  { method: 'Target.setAutoAttach', silent: rootAutoAttach },
])
  test(
    `dev-check: an unanswered ${method} spends DEV_TIMEOUT_MS in setup and is reported, not thrown`,
    HANG,
    async t => {
      const { report, lines, waitedMs } = await devCheck(t, { silent });
      assert.equal(report.settled, false);
      assertUnanswered(report.unanswered, lines, method);
      assert.equal(report.counts.unanswered, report.unanswered.length);
      assert.ok(within(waitedMs, DEV_TIMEOUT_MS), `${waitedMs} ms`);
    }
  );

test(
  'dev-check: an unanswered WebMCP.enable is named, and network settlement does not depend on it',
  HANG,
  async t => {
    const { report, lines } = await devCheck(t, {
      silent: only('WebMCP.enable'),
    });
    assertUnanswered(report.unanswered, lines, 'WebMCP.enable');
    // WebMCP tools are not part of the network window that settled describes.
    assert.equal(report.settled, true);
    assert.equal(report.counts.unanswered, report.unanswered.length);
  }
);

test(
  'dev-check on a reused tab lists a script whose map never loaded once',
  HANG,
  async t => {
    const { report, lines } = await devCheck(t, {
      exception: true,
      reload: true,
      silent: only('Page.getFrameTree'),
    });
    assert.deepEqual(report.unresolvedSourceMaps, [SCRIPT]);
    assert.equal(report.counts.unresolvedSourceMaps, 1);
    const finding = lines.find(line =>
      line.startsWith('[FINDING] SOURCEMAP_UNRESOLVED ')
    );
    assert.match(finding, /count=1 /);
    assert.equal(finding.split(SCRIPT).length - 1, 1, finding);
  }
);

test(
  'standalone live-har-monitor ends by MONITOR_MS plus its bound and discloses maps still loading',
  HANG,
  async t => {
    withEnv(t, {
      MONITOR_URL: PAGE,
      MONITOR_MS: String(WINDOW_MS),
      MONITOR_TIMEOUT_MS: String(BOUND_MS),
    });
    const { run } =
      await import('../../dist/engine/cdp-checks/live-har-monitor.mjs');
    const started = Date.now();
    const { observed, lines } = await captured(t, async dir => ({
      observed: await run(
        session(dir, { exception: true, silent: only('Page.getFrameTree') })
      ),
    }));
    assert.ok(
      within(Date.now() - started, WINDOW_MS + BOUND_MS),
      `${Date.now() - started} ms`
    );
    assert.equal(observed.summary.boundMs, BOUND_MS);
    assert.deepEqual(observed.sourceMaps?.unresolved, [SCRIPT]);
    assert.ok(
      lines.some(line =>
        line.startsWith('[FINDING] SOURCEMAP_UNRESOLVED count=1 ')
      ),
      lines.join('\n')
    );
  }
);
