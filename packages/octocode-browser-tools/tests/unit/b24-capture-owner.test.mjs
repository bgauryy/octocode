// B24: found by the round-7 retest, after seven rounds that each found one more CDP call of a
// capture that ignored its bound or one more closure that went unreported. This test does not list
// the calls: it records every call each capture recipe sends, then, for each one in turn, holds it
// (Chrome never answers) or closes the connection when it is sent, and checks the rules for all:
// - the recipe returns what it captured (its report is written, nothing thrown) and no wait runs
//   past its bound;
// - a call sent once the bound is spent is cleanup written without waiting for its answer, and is
//   named (CAPTURE_NOT_AWAITED);
// - a closure is named exactly once (CAPTURE_CONNECTION_CLOSED) with what first closed the
//   connection, and no other line reports a call that failed only because it was gone.
// Each round runs twice: with the page loaded in time, and with the bound spent before cleanup
// (dev-check's page never loads; the network captures' navigation is never answered), so cleanup
// written after the bound is held and closed on too.
// Known instances it covers: dev-check waited about 60 s past DEV_TIMEOUT_MS on an unanswered
// post-window Runtime.evaluate and reported CDP_RETRY_NEEDED; it failed with "WebSocket error"
// when the connection closed on cleanup written after the bound; the network captures listed
// cleanup as CAPTURE_NOT_AWAITED without CAPTURE_CONNECTION_CLOSED when it met the closure; the
// closure's reason said "Session already closed" instead of what closed the connection.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  PAGE,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const BOUND_MS = 150;
const WINDOW_MS = 40;
/** network-body-har-fetch-check waits at least this long for bodies in live mode. */
const BODY_WINDOW_MS = 500;
const LATENCY_MS = 2;
// Timers fire a little late: a run holds its bound when it ends within half the bound after it.
const SLACK_MS = BOUND_MS / 2;
// A call sent this long after the estimated deadline was sent once the bound was spent.
const AFTER_MS = 10;
/** What closes the connection in these runs: the closure line must name it. */
const CAUSE = 'WebSocket error: read ECONNRESET (fake)';
const HANG = { timeout: 600000 };

const recipes = [
  {
    name: 'network-events-check',
    windowMs: WINDOW_MS,
    artifact: 'NETWORK_EVENTS_COVERAGE',
    env: {
      NETEVENTS_MS: String(WINDOW_MS),
      NETEVENTS_URL: PAGE,
      NETEVENTS_TIMEOUT_MS: String(BOUND_MS),
    },
  },
  {
    name: 'network-measure-check',
    windowMs: WINDOW_MS,
    artifact: 'NETWORK_MEASURE',
    env: {
      MEASURE_URL: PAGE,
      NET_WAIT_MS: String(WINDOW_MS),
      NET_TIMEOUT_MS: String(BOUND_MS),
    },
  },
  {
    name: 'network-body-har-fetch-check',
    windowMs: BODY_WINDOW_MS,
    artifact: 'NETWORK_BODIES',
    env: {
      BODY_URL: PAGE,
      BODY_WAIT_MS: String(BODY_WINDOW_MS),
      BODY_TIMEOUT_MS: String(BOUND_MS),
    },
  },
  {
    name: 'live-har-monitor',
    windowMs: WINDOW_MS,
    artifact: 'SUMMARY',
    env: {
      MONITOR_URL: PAGE,
      MONITOR_MS: String(WINDOW_MS),
      MONITOR_TIMEOUT_MS: String(BOUND_MS),
    },
  },
  {
    name: 'dev-server-check',
    windowMs: 0,
    artifact: 'DEV_CHECK',
    dev: true,
    env: { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(BOUND_MS) },
  },
];

/** The two pages each round runs on: loaded in time, or with the bound spent before cleanup. */
const pages = recipe => [
  { name: 'loaded', options: {} },
  recipe.dev
    ? { name: 'bound spent', options: { load: false } }
    : { name: 'bound spent', hold: 'Page.navigate#0' },
];

/**
 * Fault injection on one call, `key` (`<method>#<n>`: the n-th call of that method): `hold` never
 * answers it, `close` closes the connection when it is sent. `held` names a call always held.
 */
function fault(key, kind, held) {
  const seen = new Map();
  let current;
  const next = method => {
    const n = seen.get(method) ?? 0;
    seen.set(method, n + 1);
    current = `${method}#${n}`;
  };
  return {
    closeOn: method => {
      next(method);
      return kind === 'close' && current === key;
    },
    silent: () => current === held || (kind === 'hold' && current === key),
  };
}

/** Each call's key (`<method>#<n>`), in the order the run sent them, and when it was sent. */
const keyed = calls => {
  const seen = new Map();
  return calls.map(call => {
    const n = seen.get(call.method) ?? 0;
    seen.set(call.method, n + 1);
    return { key: `${call.method}#${n}`, method: call.method, at: call.at };
  });
};

/** Runs `recipe` once on the fake page with `options`; nothing it throws escapes. */
async function runRecipe(t, recipe, options) {
  withEnv(t, recipe.env);
  const { run } = await import(
    `../../dist/engine/cdp-checks/${recipe.name}.mjs`
  );
  const exitCode = process.exitCode;
  const started = Date.now();
  let cdp;
  let error;
  const { lines } = await captured(t, async dir => {
    const settings = {
      latencyMs: LATENCY_MS,
      closeReason: CAUSE,
      ...options,
    };
    cdp = recipe.dev
      ? devCheckSession(dir, settings, {})
      : session(dir, settings);
    try {
      await run(cdp);
    } catch (thrown) {
      error = thrown;
    }
    return {};
  });
  const elapsed = Date.now() - started;
  const failedRun = process.exitCode;
  process.exitCode = exitCode;
  return { lines, cdp, error, elapsed, started, failedRun };
}

/** The rules every run keeps, whatever call was held or closed on. */
function assertRules(recipe, label, result) {
  const { lines, cdp, error, elapsed, started, failedRun } = result;
  const context = `${label}\n${lines.join('\n')}`;
  assert.equal(error, undefined, `${context}\nthrew: ${error?.stack}`);
  assert.ok(
    !failedRun,
    `${context}\nexit code ${failedRun}: an error the capture did not name`
  );
  assert.ok(
    lines.some(line => line.startsWith(`[ARTIFACT] ${recipe.artifact} `)),
    `${context}\nits report was not written`
  );
  const deadline = started + recipe.windowMs + BOUND_MS;
  assert.ok(
    elapsed <= recipe.windowMs + BOUND_MS + SLACK_MS,
    `${context}\nran ${elapsed} ms, past its bound of ${recipe.windowMs + BOUND_MS} ms`
  );
  const closures = lines.filter(line =>
    line.startsWith('[FINDING] CAPTURE_CONNECTION_CLOSED ')
  );
  if (cdp.closed()) {
    assert.equal(closures.length, 1, `${context}\nnot named exactly once`);
    assert.ok(closures[0].includes(CAUSE), `${context}\nnot named by its cause`);
    // Only the closure line speaks of it: no call that failed for it is reported on its own.
    const mentions = lines.filter(line =>
      /Session (already )?closed|ECONNRESET/.test(line)
    );
    assert.deepEqual(mentions, closures, context);
  } else assert.equal(closures.length, 0, context);
  // A call sent once the bound was spent is cleanup written without waiting, and named.
  const late = cdp.calls.filter(call => call.at >= deadline + AFTER_MS);
  const named = method =>
    lines.filter(line =>
      line.startsWith(
        `[FINDING] CAPTURE_NOT_AWAITED phase=stop method=${method} `
      )
    ).length;
  // A call that met the closure is not named: Chrome dropped what the connection set up.
  if (!cdp.closed())
    for (const method of new Set(late.map(call => call.method)))
      assert.ok(
        named(method) >= late.filter(call => call.method === method).length,
        `${context}\n${method} was sent after the bound without being named as cleanup not awaited`
      );
}

for (const recipe of recipes)
  for (const page of pages(recipe))
    test(
      `B24: ${recipe.name} (${page.name}) keeps its bound and names one closure, whichever call is held or closed on`,
      HANG,
      async t => {
        const baseline = await runRecipe(t, recipe, {
          ...page.options,
          ...fault(undefined, 'none', page.hold),
        });
        assertRules(recipe, 'no fault', baseline);
        const calls = keyed(baseline.cdp.calls).filter(
          call => call.key !== page.hold
        );
        assert.ok(calls.length > 1, baseline.lines.join('\n'));
        for (const call of calls)
          for (const kind of ['hold', 'close']) {
            const result = await runRecipe(t, recipe, {
              ...page.options,
              ...fault(call.key, kind, page.hold),
            });
            assertRules(recipe, `${kind} ${call.key}`, result);
          }
      }
    );
