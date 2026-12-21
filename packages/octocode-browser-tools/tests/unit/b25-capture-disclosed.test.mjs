// B25: found by the round-8 retest. Each gap was a wait or a call a capture made without saying so.
// - N1: a cleanup call sent while the bound still had time, and never answered, was named nowhere.
//   dev-check's WebMCP.disable waited its own 500 ms and the failure was dropped; any other cleanup
//   call (Debugger.disable, IO.close) waited to the bound and only a later row's spentBy hinted at
//   it. A cleanup call goes through the capture's session, which decides its wait (never past the
//   bound) and names it when no answer came (CAPTURE_UNANSWERED phase=stop, in unanswered).
// - N2: before the capture began, the runner's readiness check of the tab it opened (the first
//   Runtime.evaluate) waited 15 s of its own when Chrome did not answer, beyond --timeout, and the
//   reply did not say so. It waits no longer than the connection's request deadline (--timeout),
//   and the reply names the call.
// - N3: a paused target that attaches once the bound is spent is still released
//   (Runtime.runIfWaitingForDebugger on its own session) so it does not stay paused; that call is
//   named as cleanup sent without waiting (CAPTURE_NOT_AWAITED).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  LATE_WORKER_SESSION,
  PAGE,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const BOUND_MS = 1000;
const LATENCY_MS = 2;
// Timers fire late on a loaded machine: a run holds its bound when it ends within one more bound.
const SLACK_MS = BOUND_MS;
const HANG = { timeout: 60000 };

/** The unanswered row and the finding line naming `method` (sent by `by`) in `lines`. */
const named = (lines, code, method, by) =>
  lines.filter(
    line =>
      line.startsWith(`[FINDING] ${code} phase=stop method=${method} `) &&
      line.includes(` by=${by} `)
  );

test(
  'N1: dev-check names an unanswered WebMCP.disable and waits for it no later than its bound',
  HANG,
  async t => {
    withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(BOUND_MS) });
    const { run } =
      await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
    const saved = {};
    const started = Date.now();
    const { lines } = await captured(t, async dir => {
      await run(
        devCheckSession(
          dir,
          {
            latencyMs: LATENCY_MS,
            silent: method => method === 'WebMCP.disable',
          },
          saved
        )
      );
      return {};
    });
    const elapsed = Date.now() - started;
    const context = lines.join('\n');
    assert.ok(
      elapsed <= BOUND_MS + SLACK_MS,
      `${context}\nran ${elapsed} ms, past its bound of ${BOUND_MS} ms`
    );
    const rows = (saved.report.unanswered ?? []).filter(
      row => row.method === 'WebMCP.disable'
    );
    assert.equal(rows.length, 1, `${context}\n${JSON.stringify(saved.report)}`);
    assert.equal(rows[0].phase, 'stop');
    assert.equal(rows[0].by, 'WebMCP');
    assert.ok(rows[0].waitedMs > 0, JSON.stringify(rows[0]));
    assert.equal(
      named(lines, 'CAPTURE_UNANSWERED', 'WebMCP.disable', 'WebMCP').length,
      1,
      context
    );
    // Cleanup comes after the window, and WebMCP is not part of it: settled is unchanged.
    assert.equal(saved.report.settled, true);
  }
);

test(
  'N1: any cleanup call the capture’s session sent in time and Chrome never answered is named',
  HANG,
  async t => {
    withEnv(t, {
      MONITOR_URL: PAGE,
      MONITOR_MS: '40',
      MONITOR_TIMEOUT_MS: String(BOUND_MS),
    });
    const { run } =
      await import('../../dist/engine/cdp-checks/live-har-monitor.mjs');
    const started = Date.now();
    const { lines } = await captured(t, async dir => {
      await run(
        session(dir, {
          latencyMs: LATENCY_MS,
          exception: true,
          silent: method => method === 'Debugger.disable',
        })
      );
      return {};
    });
    const elapsed = Date.now() - started;
    const context = lines.join('\n');
    assert.ok(elapsed <= 40 + BOUND_MS + SLACK_MS, `${context}\n${elapsed} ms`);
    assert.equal(
      named(lines, 'CAPTURE_UNANSWERED', 'Debugger.disable', 'sourceMaps')
        .length,
      1,
      context
    );
  }
);

test(
  'N3: a paused target attaching once the bound is spent is released, and that call is named',
  HANG,
  async t => {
    const bound = 300;
    withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(bound) });
    const { run } =
      await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
    const saved = {};
    const started = Date.now();
    let cdp;
    const { lines } = await captured(t, async dir => {
      // The page never loads: the window runs to the bound, and cleanup is written after it.
      cdp = devCheckSession(
        dir,
        { latencyMs: LATENCY_MS, load: false, lateWorker: true },
        saved
      );
      await run(cdp);
      return {};
    });
    const context = lines.join('\n');
    const resumes = cdp.calls.filter(
      call =>
        call.method === 'Runtime.runIfWaitingForDebugger' &&
        call.sessionId === LATE_WORKER_SESSION
    );
    // Still sent, once the bound was spent: the target must not stay paused.
    assert.equal(resumes.length, 1, context);
    assert.ok(resumes[0].at >= started + bound, context);
    const lineRows = named(
      lines,
      'CAPTURE_NOT_AWAITED',
      'Runtime.runIfWaitingForDebugger',
      'relatedTargets'
    );
    assert.equal(lineRows.length, 1, context);
    assert.ok(lineRows[0].includes(` session=${LATE_WORKER_SESSION} `));
    assert.ok(
      (saved.report.unanswered ?? []).some(
        row =>
          row.method === 'Runtime.runIfWaitingForDebugger' &&
          row.sessionId === LATE_WORKER_SESSION &&
          row.phase === 'stop' &&
          row.spentBy !== undefined
      ),
      JSON.stringify(saved.report.unanswered)
    );
  }
);

/** A fake Chrome on a free port (`hold`: the page command it never answers); stopped after `t`. */
async function fakeChrome(t, hold) {
  const port = await freePort();
  const child = spawn(
    process.execPath,
    [
      join(skill, 'tests/fixtures/fake-chrome.mjs'),
      `--remote-debugging-port=${port}`,
      ...(hold ? [`--hold=${hold}`] : []),
    ],
    { stdio: ['ignore', 'pipe', 'inherit'] }
  );
  t.after(async () => {
    if (child.exitCode !== null) return;
    const exited = new Promise(resolve => child.once('exit', resolve));
    child.kill();
    await exited;
  });
  await new Promise((resolve, reject) => {
    child.stdout.once('data', resolve);
    child.once('exit', reject);
  });
  return port;
}

/** Runs a capture recipe on a new tab through the runner; its stdout, exit code and run time. */
async function runOnNewTab(t, port, timeoutMs) {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-b25-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const started = Date.now();
  const child = spawn(
    process.execPath,
    [
      join(skill, 'dist/engine/cdp-runner.mjs'),
      join(skill, 'dist/engine/cdp-checks/network-events-check.mjs'),
      '--port',
      port,
      '--new-tab',
      'about:blank',
      '--timeout',
      String(timeoutMs),
    ],
    {
      cwd,
      env: {
        ...process.env,
        NETEVENTS_MS: '50',
        NETEVENTS_URL: PAGE,
        NETEVENTS_TIMEOUT_MS: '300',
      },
      stdio: ['ignore', 'pipe', 'pipe'],
    }
  );
  let stdout = '';
  let stderr = '';
  child.stdout.on('data', chunk => (stdout += chunk));
  child.stderr.on('data', chunk => (stderr += chunk));
  const code = await new Promise(resolve => child.once('exit', resolve));
  return { code, stdout, stderr, elapsed: Date.now() - started };
}

test(
  'N2: the runner’s readiness check of a new tab waits no longer than --timeout, and the reply names it',
  HANG,
  async t => {
    const timeoutMs = 1000;
    const baseline = await runOnNewTab(t, await fakeChrome(t), timeoutMs);
    assert.equal(baseline.code, 0, baseline.stderr);
    const held = await runOnNewTab(
      t,
      await fakeChrome(t, 'Runtime.evaluate#0'),
      timeoutMs
    );
    const context = `${held.stdout}\n${held.stderr}`;
    assert.equal(held.code, 0, context);
    // The held check cost no more than the deadline the caller set for one CDP request.
    assert.ok(
      held.elapsed <= baseline.elapsed + timeoutMs + SLACK_MS,
      `${context}\nran ${held.elapsed} ms; ${baseline.elapsed} ms unheld, --timeout ${timeoutMs}`
    );
    // The reply (stdout findings) names the call that did not answer.
    assert.match(held.stdout, /^\[FINDING\] \S+ method=Runtime\.evaluate /m);
    assert.doesNotMatch(baseline.stdout, /method=Runtime\.evaluate/);
  }
);
