// B21: what a setup stall leaves in the reply. The fake page (fixtures/capture-session) answers
// every call after LATENCY_MS except the ones a test silences. Found by the round-4 retest:
// - a call sent once something else (a WebMCP wait, the window, a map that never loads) spent the
//   bound was reported as Chrome not answering; it was never given time, so it is named as not sent
//   (setup) or not awaited (cleanup), with what spent the bound;
// - after setup stopped short, the monitor still read the page (Runtime.evaluate) for its summary;
// - DEV_CHECK_SETUP_UNFINISHED was a [NOTE], which the reply drops, and the report did not say it;
// - on a reused tab, scripts of the previous document (replayed by Debugger.enable) were listed in
//   unresolvedSourceMaps;
// - one stalled method sent by two consumers (capture setup and WebMCP setup) gave two rows that
//   did not say which consumer sent each.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import {
  PAGE,
  SCRIPT,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';

const LATENCY_MS = 5;
const DEV_TIMEOUT_MS = 400;
// Longer than the WebMCP setup wait (500 ms per call).
const WEBMCP_OUTLASTED_MS = 900;
const HANG = { timeout: 20000 };
const only = name => method => method === name;
const FINDING =
  /^\[FINDING\] (CAPTURE_[A-Z_]+) phase=(\S+) method=(\S+) (?:session=\S+ )?by=(\S+) /;

/** Runs dev-check against the fake page; resolves its report, stdout lines and the session. */
async function devCheck(t, options, env = {}) {
  withEnv(t, {
    DEV_URL: PAGE,
    DEV_TIMEOUT_MS: String(DEV_TIMEOUT_MS),
    ...env,
  });
  const { run } =
    await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
  const saved = {};
  let cdp;
  const { lines, summary } = await captured(t, async dir => {
    cdp = devCheckSession(dir, { latencyMs: LATENCY_MS, ...options }, saved);
    await run(cdp);
    return {
      summary: JSON.parse(
        readFileSync(join(dir, 'network-summary.json'), 'utf8')
      ),
    };
  });
  return { report: saved.report, lines, summary, cdp };
}

/**
 * The invariant: a row says Chrome did not answer only for a call Chrome was given time to answer
 * (waitedMs > 0) and that the fake page never answers; any other row names what spent the bound
 * before it, and its finding line says not sent / not awaited.
 */
function assertHonestRows(rows, lines, silent) {
  for (const row of rows) {
    assert.equal(typeof row.by, 'string', JSON.stringify(row));
    if (row.spentBy === undefined) {
      assert.ok(row.waitedMs > 0, JSON.stringify(row));
      assert.ok(silent(row.method, {}, row.sessionId), JSON.stringify(row));
    } else {
      assert.equal(row.waitedMs, 0, JSON.stringify(row));
      assert.match(row.reason, new RegExp(`before ${row.method}`));
      assert.ok(row.reason.includes(row.spentBy), JSON.stringify(row));
    }
  }
  for (const line of lines) {
    if (!line.startsWith('[FINDING] CAPTURE_')) continue;
    const [, code, phase, method, by] = line.match(FINDING) ?? [];
    assert.ok(code, line);
    const row = rows.find(
      call => call.phase === phase && call.method === method && call.by === by
    );
    assert.ok(row, line);
    assert.equal(
      code,
      row.spentBy === undefined
        ? 'CAPTURE_UNANSWERED'
        : phase === 'setup' || row.notSent !== undefined
          ? 'CAPTURE_NOT_SENT'
          : 'CAPTURE_NOT_AWAITED',
      line
    );
  }
}

test(
  'dev-check: a setup call sent after a WebMCP wait spent the bound is not sent, naming the wait',
  HANG,
  async t => {
    const silent = only('WebMCP.enable');
    // The WebMCP wait (500 ms at most) outlasts this bound: it spends it.
    const { report, lines } = await devCheck(t, { silent });
    assertHonestRows(report.unanswered, lines, silent);
    const first = report.unanswered.find(row => row.by === 'capture');
    assert.equal(first?.method, 'Runtime.enable', JSON.stringify(report));
    assert.match(first.spentBy, /WebMCP\.enable/);
    assert.ok(
      lines.some(line =>
        line.startsWith(
          '[FINDING] CAPTURE_NOT_SENT phase=setup method=Runtime.enable '
        )
      ),
      lines.join('\n')
    );
  }
);

test(
  'dev-check: cleanup sent after the window spent the bound is not awaited, naming the window',
  HANG,
  async t => {
    const silent = () => false;
    const { report, lines } = await devCheck(t, { load: false });
    assert.equal(report.settled, false);
    assertHonestRows(report.unanswered ?? [], lines, silent);
    const cleanup = (report.unanswered ?? []).filter(
      row => row.phase === 'stop'
    );
    assert.ok(cleanup.length, JSON.stringify(report));
    for (const row of cleanup) assert.match(row.spentBy, /window/);
  }
);

test(
  'dev-check: a source map that never loads spends the bound after cleanup, not before it',
  HANG,
  async t => {
    const silent = only('Page.getFrameTree');
    const { report, lines } = await devCheck(t, { exception: true, silent });
    assert.deepEqual(report.unresolvedSourceMaps, [SCRIPT]);
    assertHonestRows(report.unanswered ?? [], lines, silent);
  }
);

test(
  'live-har-monitor: after setup stopped short, the page is not read and the summary says so',
  HANG,
  async t => {
    const deadline = Date.now() + DEV_TIMEOUT_MS;
    let cdp;
    const { observed } = await captured(t, async dir => {
      cdp = session(dir, {
        latencyMs: LATENCY_MS,
        silent: only('Network.enable'),
      });
      return {
        observed: await monitor(cdp, {
          url: PAGE,
          monitorMs: DEV_TIMEOUT_MS,
          waitUntil: 'load',
          deadline,
        }),
      };
    });
    assert.equal(observed.settled, false);
    // No Runtime.evaluate reaches the page: not the long-task observer, not the snapshot.
    assert.ok(!cdp.sent.includes('Runtime.evaluate'), cdp.sent.join(' '));
    assert.equal(observed.summary.target, null);
    assert.match(observed.summary.targetNotRead, /setup/);
  }
);

test(
  'dev-check: setup that stopped short is stated in the report and as a finding the reply carries',
  HANG,
  async t => {
    const { report, lines, summary } = await devCheck(t, {
      silent: only('Page.enable'),
    });
    assert.match(report.setupUnfinished, /DEV_TIMEOUT_MS/);
    assert.equal(report.finalUrl, null);
    assert.ok(
      lines.some(line =>
        line.startsWith('[FINDING] DEV_CHECK_SETUP_UNFINISHED ')
      ),
      lines.join('\n')
    );
    assert.ok(!lines.some(line => line.startsWith('[NOTE] DEV_CHECK_')));
    assert.equal(summary.target, null);
    assert.equal(typeof summary.targetNotRead, 'string');
  }
);

test(
  'dev-check on a reused tab lists only source maps of the checked document',
  HANG,
  async t => {
    const { report } = await devCheck(t, { previous: true });
    assert.equal(
      report.unresolvedSourceMaps,
      undefined,
      JSON.stringify(report)
    );
    assert.equal(report.counts.unresolvedSourceMaps, undefined);
    // The previous document's map does not hold the check until its bound.
    assert.ok(report.elapsedMs < DEV_TIMEOUT_MS, `${report.elapsedMs} ms`);
  }
);

for (const method of ['Runtime.enable', 'Page.enable'])
  test(
    `dev-check: a stalled ${method} sent by two consumers gives one row per consumer, each naming it`,
    HANG,
    async t => {
      const silent = only(method);
      // A bound longer than the WebMCP wait: both consumers send the call and get no answer.
      const { report, lines } = await devCheck(
        t,
        { silent },
        { DEV_TIMEOUT_MS: String(WEBMCP_OUTLASTED_MS) }
      );
      assertHonestRows(report.unanswered, lines, silent);
      const rows = report.unanswered.filter(row => row.method === method);
      assert.deepEqual(
        rows.map(row => row.by).toSorted(),
        ['WebMCP', 'capture'],
        JSON.stringify(rows)
      );
      for (const row of rows)
        assert.ok(
          lines.some(line =>
            line.startsWith(
              `[FINDING] CAPTURE_UNANSWERED phase=setup method=${method} by=${row.by} `
            )
          ),
          lines.join('\n')
        );
    }
  );
