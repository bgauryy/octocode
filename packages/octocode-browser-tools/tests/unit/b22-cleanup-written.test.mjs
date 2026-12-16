// B22: what a capture's cleanup does once its bound is spent. The fake page
// (fixtures/capture-session) answers every call except the ones a test silences, and like the real
// connection writes nothing once closed. Found by the round-5 retest:
// - K1: with the bound spent at stop, cleanup sent one call, waited for its answer, and the runner
//   closed the connection before the next was written; the reply still named every cleanup call
//   as sent without waiting. Every cleanup call must be written before stop returns, and a row
//   says sent only for a call that was written;
// - K2: when Target.getTargets went unanswered after Target.setDiscoverTargets{discover:true} was
//   answered, cleanup never turned discovery off;
// - K3: after setup stopped short, dev-check still evaluated script in the page (the WebMCP
//   fallback discovery).
import test from 'node:test';
import assert from 'node:assert/strict';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { printCaptureGaps } from '../../dist/engine/cdp-checks/live-har-wait.mjs';
import { observeTargetEvents } from '../../dist/engine/target-events.mjs';
import {
  PAGE,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const LATENCY_MS = 5;
const BOUND_MS = 300;
const HANG = { timeout: 20000 };
const only = name => method => method === name;
const key = call => `${call.method}@${call.sessionId ?? ''}`;
/** A cleanup call: it turns off what setup turned on. */
const isCleanup = call =>
  call.params?.discover === false ||
  call.params?.autoAttach === false ||
  call.method.endsWith('.disable') ||
  call.method === 'Target.detachFromTarget';

/**
 * The invariant: every stop row names a cleanup call, and it says the call was sent (sent without
 * waiting, or unanswered) exactly when the call was written to the connection; its finding line
 * says the same.
 */
function assertRowsMatchWrites(rows, written) {
  const left = written.filter(isCleanup).map(key);
  for (const row of rows.filter(call => call.phase === 'stop')) {
    const index = left.indexOf(key(row));
    if (row.notSent === undefined) {
      assert.ok(
        index >= 0,
        `named as sent, not written: ${JSON.stringify(row)}`
      );
      left.splice(index, 1);
    } else {
      assert.equal(
        index,
        -1,
        `named as not sent, written: ${JSON.stringify(row)}`
      );
      assert.match(row.reason, /^not sent/);
    }
  }
  const lines = [];
  printCaptureGaps(
    { sharedWorkersNotCaptured: [], unobserved: [], unanswered: rows },
    line => lines.push(line)
  );
  for (const row of rows.filter(call => call.phase === 'stop')) {
    const line = lines.find(text =>
      text.includes(` phase=stop method=${row.method} `)
    );
    assert.ok(line, lines.join('\n'));
    assert.match(
      line,
      row.notSent !== undefined
        ? /^\[FINDING\] CAPTURE_NOT_SENT /
        : row.spentBy !== undefined
          ? /^\[FINDING\] CAPTURE_NOT_AWAITED /
          : /^\[FINDING\] CAPTURE_UNANSWERED /
    );
  }
}

test(
  'K1: with the bound spent at stop, every cleanup call is written before the connection closes',
  HANG,
  async t => {
    // Chrome never answers turning discovery off: cleanup must not wait on it to send the rest.
    const silent = (method, params) =>
      method === 'Target.setDiscoverTargets' && params.discover === false;
    let cdp;
    const { observed } = await captured(t, async dir => {
      cdp = session(dir, { latencyMs: LATENCY_MS, silent, load: false });
      const result = await monitor(cdp, {
        url: PAGE,
        monitorMs: BOUND_MS,
        waitUntil: 'load',
        deadline: Date.now() + BOUND_MS,
      });
      // The runner closes the connection as soon as the check returns.
      cdp.close();
      return { observed: result };
    });
    const written = cdp.calls.filter(isCleanup);
    assert.ok(
      written.some(call => call.params.discover === false),
      JSON.stringify(written)
    );
    assert.ok(
      written.some(
        call =>
          call.method === 'Target.setAutoAttach' &&
          call.params.autoAttach === false
      ),
      JSON.stringify(written)
    );
    const stop = observed.unanswered.filter(row => row.phase === 'stop');
    assert.ok(stop.length, JSON.stringify(observed.unanswered));
    for (const row of stop) assert.match(row.spentBy, /window/);
    assertRowsMatchWrites(observed.unanswered, cdp.calls);
  }
);

test(
  'K1: a cleanup call the connection refused to write is named as not sent',
  HANG,
  async t => {
    let cdp;
    let rows;
    await captured(t, async dir => {
      cdp = session(dir);
      const bound = { deadline: Date.now() + 60000 };
      const observation = await observeTargetEvents(
        cdp,
        ['Network'],
        undefined,
        bound
      );
      // The bound is spent, and the open connection refuses to write any cleanup call.
      bound.deadline = Date.now();
      bound.spentBy = 'the test';
      const send = cdp.send;
      cdp.send = async (method, params, ...rest) => {
        if (isCleanup({ method, params }))
          throw Object.assign(new Error('frame refused'), { notSent: true });
        return send(method, params, ...rest);
      };
      await observation.stop();
      rows = observation.unanswered();
      return {};
    });
    const stop = rows.filter(row => row.phase === 'stop');
    assert.ok(stop.length, JSON.stringify(rows));
    for (const row of stop) assert.notEqual(row.notSent, undefined);
    assertRowsMatchWrites(rows, cdp.calls);
  }
);

test(
  'L2: a connection closed before cleanup gets one closure on the bound, no row per cleanup call',
  HANG,
  async t => {
    let cdp;
    let rows;
    let bound;
    await captured(t, async dir => {
      cdp = session(dir);
      bound = { deadline: Date.now() + 60000 };
      const observation = await observeTargetEvents(
        cdp,
        ['Network'],
        undefined,
        bound
      );
      // The bound is spent, and the connection closed before cleanup.
      bound.deadline = Date.now();
      bound.spentBy = 'the test';
      cdp.close();
      await observation.stop();
      rows = observation.unanswered();
      return {};
    });
    assert.deepEqual(
      rows.filter(row => row.phase === 'stop'),
      []
    );
    assert.match(bound.closed?.reason ?? '', /closed/);
    assert.equal(typeof bound.closed?.at, 'number');
    assertRowsMatchWrites(rows, cdp.calls);
  }
);

test(
  'K2: discovery Chrome turned on is turned off at cleanup when Target.getTargets goes unanswered',
  HANG,
  async t => {
    let cdp;
    let rows;
    await captured(t, async dir => {
      cdp = session(dir, { silent: only('Target.getTargets') });
      const observation = await observeTargetEvents(
        cdp,
        ['Network'],
        undefined,
        { deadline: Date.now() + BOUND_MS }
      );
      await observation.stop();
      rows = observation.unanswered();
      return {};
    });
    const on = cdp.calls.findIndex(call => call.params?.discover === true);
    const off = cdp.calls.findIndex(call => call.params?.discover === false);
    assert.ok(on >= 0 && off > on, JSON.stringify(cdp.calls));
    assert.deepEqual(
      rows.map(row => [row.phase, row.method]),
      [
        ['setup', 'Target.getTargets'],
        ['stop', 'Target.setDiscoverTargets'],
        ['stop', 'Target.setAutoAttach'],
      ]
    );
    assertRowsMatchWrites(rows, cdp.calls);
  }
);

test(
  'K3: after setup stopped short, dev-check evaluates nothing in the page and says so',
  HANG,
  async t => {
    withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(BOUND_MS) });
    const { run } =
      await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
    const saved = {};
    let cdp;
    const { lines } = await captured(t, async dir => {
      cdp = devCheckSession(
        dir,
        { latencyMs: LATENCY_MS, silent: only('Page.enable') },
        saved
      );
      await run(cdp);
      return {};
    });
    assert.match(saved.report.setupUnfinished, /DEV_TIMEOUT_MS/);
    assert.ok(!cdp.sent.includes('Runtime.evaluate'), cdp.sent.join(' '));
    assert.match(saved.report.setupUnfinished, /WebMCP/);
    assert.ok(
      lines.some(
        line =>
          line.startsWith('[FINDING] DEV_CHECK_SETUP_UNFINISHED ') &&
          line.includes('WebMCP')
      ),
      lines.join('\n')
    );
  }
);
