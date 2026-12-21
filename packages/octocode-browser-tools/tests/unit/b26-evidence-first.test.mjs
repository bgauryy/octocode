// B26: found by the round-9 retest.
// - R10-1: optional work (WebMCP discovery and its WebMCP.disable, source maps and their
//   Debugger.disable) ran before the core evidence (the dev-check screenshot, the page's URL and
//   title, the monitor's page read), so one unanswered optional call spent the bound and the page
//   that loaded in 61 ms had no screenshot, URL or title. Core reads come first: a stuck optional
//   call costs only its own row, which still names it.
// - R10-2: the runner's readiness check of a tab it opened waited the connection's --timeout
//   (60 s), which the check tools do not expose: a capture's own bound (NET_TIMEOUT_MS ...) did not
//   bound the run. The bound now counts from the run's first wait on the page: the readiness check
//   waits no later than it, and a check slower than it is named.
// - R10-3: a paused target attaching after the deadline, before the window noticed it had spent the
//   bound, named 'the steps before it' while every other row named the window.
// - R10-4: one dev-check reply printed two unanswered counts (the monitor's metric line and
//   dev-check.json): the printed count is the file's.
// - Observation: a tab a call opens is kept (the documented default); the reply says so.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  PAGE,
  PAUSED_WORKER_SESSION,
  SCRIPT,
  captured,
  devCheckSession,
  session,
  withEnv,
} from '../fixtures/capture-session.mjs';
import { freePortText as freePort } from '../fixtures/free-port.mjs';
import { captureResult } from '../../dist/engine/capture-result.mjs';

const skill = join(import.meta.dirname, '../..');
const BOUND_MS = 1000;
const LATENCY_MS = 2;
// Timers fire late on a loaded machine: a run holds its bound when it ends within one more bound.
const SLACK_MS = BOUND_MS;
const HANG = { timeout: 180000 };

/**
 * Chrome's answers beyond the fake page's own: the page's source map loads through Chrome (its
 * frame, a network resource stream, one read).
 */
const mapAnswers = method =>
  ({
    'Page.getFrameTree': { frameTree: { frame: { id: 'main' } } },
    'Network.loadNetworkResource': {
      resource: { success: true, stream: 'map-stream' },
    },
    'IO.read': {
      data: JSON.stringify({
        version: 3,
        sources: ['app.ts'],
        names: [],
        mappings: 'AAAA',
      }),
      eof: true,
    },
  })[method];

/** Runs dev-check on the fake page with `options`; its report, lines and run time. */
async function devCheck(t, env, options) {
  withEnv(t, { DEV_URL: PAGE, DEV_TIMEOUT_MS: String(BOUND_MS), ...env });
  const { run } =
    await import('../../dist/engine/cdp-checks/dev-server-check.mjs');
  const saved = {};
  const started = Date.now();
  let cdp;
  const { lines } = await captured(t, async dir => {
    cdp = devCheckSession(dir, { latencyMs: LATENCY_MS, ...options }, saved);
    await run(cdp);
    return {};
  });
  return {
    report: saved.report,
    lines,
    cdp,
    elapsed: Date.now() - started,
    context: `${lines.join('\n')}\n${JSON.stringify(saved.report)}`,
  };
}

/**
 * Runs `work` on a mocked clock (setTimeout, setInterval and Date) advanced one millisecond at a
 * time, with the callbacks and I/O each step started drained before the next: timers fire in the
 * order of their due times, however late the machine runs them.
 */
async function onMockedClock(t, work) {
  t.mock.timers.enable({
    apis: ['setTimeout', 'setInterval', 'Date'],
    now: Date.now(),
  });
  const running = work();
  const settled = running.then(
    () => true,
    () => true
  );
  for (let over = false; !over;) {
    t.mock.timers.tick(1);
    over = await Promise.race([
      settled,
      new Promise(resolve => setImmediate(() => resolve(false))),
    ]);
  }
  return running;
}

/** The core evidence of a page dev-check loaded: its screenshot, final URL and title. */
function assertPageRead({ report, lines, context }) {
  assert.equal(report.screenshotSkipped, undefined, context);
  assert.equal(report.pageNotRead, undefined, context);
  assert.ok(report.screenshot, context);
  assert.equal(report.finalUrl, PAGE, context);
  assert.equal(report.title, 'app', context);
  assert.ok(
    !lines.some(line =>
      /^\[FINDING\] DEV_CHECK_(SCREENSHOT_SKIPPED|PAGE_NOT_READ) /.test(line)
    ),
    context
  );
}

test(
  'R10-1: an unanswered WebMCP.disable costs only its row: the screenshot, final URL and title are kept',
  HANG,
  async t => {
    const result = await devCheck(
      t,
      {},
      {
        silent: method => method === 'WebMCP.disable',
      }
    );
    assertPageRead(result);
    const { report, lines, context, elapsed } = result;
    // Still named (N1): the cleanup Chrome never answered, with the time it had.
    const rows = (report.unanswered ?? []).filter(
      row => row.method === 'WebMCP.disable'
    );
    assert.equal(rows.length, 1, context);
    assert.equal(rows[0].by, 'WebMCP', context);
    assert.ok(
      lines.some(line =>
        line.startsWith(
          '[FINDING] CAPTURE_UNANSWERED phase=stop method=WebMCP.disable '
        )
      ),
      context
    );
    assert.ok(elapsed <= BOUND_MS + SLACK_MS, `${context}\nran ${elapsed} ms`);
  }
);

test(
  'R10-1: a source map that never loads costs only its own listing: the screenshot, final URL and title are kept',
  HANG,
  async t => {
    const result = await devCheck(
      t,
      {},
      {
        exception: true,
        answers: mapAnswers,
        silent: method => method === 'Network.loadNetworkResource',
      }
    );
    assertPageRead(result);
    assert.deepEqual(
      result.report.unresolvedSourceMaps,
      [SCRIPT],
      result.context
    );
  }
);

test(
  'R10-1: the monitor reads the page before its source-map pass, so an unanswered Debugger.disable leaves the page read',
  HANG,
  async t => {
    withEnv(t, {
      MONITOR_URL: PAGE,
      MONITOR_MS: '40',
      MONITOR_TIMEOUT_MS: String(BOUND_MS),
    });
    const { run } =
      await import('../../dist/engine/cdp-checks/live-har-monitor.mjs');
    let summary;
    const { lines } = await captured(t, async dir => {
      const observed = await run(
        session(dir, {
          latencyMs: LATENCY_MS,
          exception: true,
          answers: mapAnswers,
          silent: method => method === 'Debugger.disable',
        })
      );
      summary = JSON.parse(readFileSync(observed.summaryPath, 'utf8'));
      return {};
    });
    const context = `${lines.join('\n')}\n${JSON.stringify(summary)}`;
    assert.equal(summary.targetNotRead, undefined, context);
    // The cleanup is still named.
    assert.ok(
      lines.some(line =>
        line.startsWith(
          '[FINDING] CAPTURE_UNANSWERED phase=stop method=Debugger.disable '
        )
      ),
      context
    );
  }
);

test(
  'R10-3: a paused target released after the deadline names the window that spent the bound, as every other row does',
  HANG,
  async t => {
    // The page never loads: the window runs to the deadline. A worker attaches paused at the
    // deadline (the bound is spent from that instant), before the window's next look at the clock.
    // On wall time a loaded machine can run the window's last look, due before the deadline, after
    // it: the capture ends and stops listening before the worker's timer runs. The mocked clock
    // fires them in the order they are due.
    const { report, cdp, context } = await onMockedClock(t, () =>
      devCheck(
        t,
        { DEV_WAIT_UNTIL: 'networkIdle' },
        { load: false, pausedWorkerAfterMs: BOUND_MS }
      )
    );
    const released = cdp.calls.filter(
      call =>
        call.method === 'Runtime.runIfWaitingForDebugger' &&
        call.sessionId === PAUSED_WORKER_SESSION
    );
    assert.equal(released.length, 1, context);
    assert.equal(released[0].at, cdp.runStartedAt + BOUND_MS, context);
    const rows = (report.unanswered ?? []).filter(
      row => row.spentBy !== undefined
    );
    assert.ok(
      rows.some(row => row.sessionId === PAUSED_WORKER_SESSION),
      context
    );
    for (const row of rows)
      assert.equal(
        row.spentBy,
        'the window (waitUntil=networkIdle not met)',
        `${context}\n${JSON.stringify(row)}`
      );
  }
);

test(
  'R10-4: a dev-check reply prints one unanswered count, the one dev-check.json holds',
  HANG,
  async t => {
    // The monitor's cleanup is unanswered (its row); dev-check's reads and WebMCP.disable come
    // after the bound (rows the monitor never sees).
    const { report, lines, context } = await devCheck(
      t,
      {},
      {
        silent: (method, params) =>
          method === 'Target.setAutoAttach' && params?.autoAttach === false,
      }
    );
    const total = report.counts.unanswered;
    assert.ok(total > 1, context);
    const printed = lines
      .filter(line => line.startsWith('[METRIC] '))
      .flatMap(line => [...line.matchAll(/ unanswered=(\d+)/g)])
      .map(match => Number(match[1]));
    assert.deepEqual(printed, [total], context);
    // One finding line per row, too.
    const rows = lines.filter(line =>
      /^\[FINDING\] CAPTURE_(UNANSWERED|NOT_SENT|NOT_AWAITED) /.test(line)
    );
    assert.equal(rows.length, total, context);
  }
);

/** A fake Chrome on a free port (`flags`: its --hold / --delay); stopped after `t`. */
async function fakeChrome(t, flags = []) {
  const port = await freePort();
  const child = spawn(
    process.execPath,
    [
      join(skill, 'tests/fixtures/fake-chrome.mjs'),
      `--remote-debugging-port=${port}`,
      ...flags,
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

const WINDOW_MS = 50;

/**
 * Runs network-events-check on a new tab through the runner with the connection's default
 * request deadline (the check tools do not expose --timeout); its stdout, exit code and run time.
 */
async function runOnNewTab(t, port, boundMs, runnerFlags = ['--keep-tab']) {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-b26-'));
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
      ...runnerFlags,
    ],
    {
      cwd,
      env: {
        ...process.env,
        NETEVENTS_MS: String(WINDOW_MS),
        NETEVENTS_URL: PAGE,
        NETEVENTS_TIMEOUT_MS: String(boundMs),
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

const READINESS =
  /^\[FINDING\] NEW_TAB_LOAD_UNCONFIRMED method=Runtime\.evaluate /m;

test(
  'R10-2: the recipe’s bound bounds the whole run, the new tab’s readiness check included',
  HANG,
  async t => {
    const boundMs = 2000;
    const baseline = await runOnNewTab(t, await fakeChrome(t), boundMs);
    assert.equal(baseline.code, 0, baseline.stderr);
    assert.doesNotMatch(baseline.stdout, READINESS);
    // The readiness check and the capture's navigation are never answered: both share one bound.
    const held = await runOnNewTab(
      t,
      await fakeChrome(t, ['--hold=Runtime.evaluate#0,Page.navigate#0']),
      boundMs
    );
    const context = `${held.stdout}\n${held.stderr}`;
    assert.equal(held.code, 0, context);
    assert.ok(
      held.elapsed <= baseline.elapsed + boundMs + SLACK_MS,
      `${context}\nran ${held.elapsed} ms; ${baseline.elapsed} ms unheld, bound ${boundMs} ms`
    );
    assert.match(held.stdout, READINESS);
  }
);

test(
  'R10-2: a readiness check answered only after the bound is named, and the run does not wait for it',
  HANG,
  async t => {
    const boundMs = 1000;
    const baseline = await runOnNewTab(t, await fakeChrome(t), boundMs);
    assert.equal(baseline.code, 0, baseline.stderr);
    const slow = await runOnNewTab(
      t,
      await fakeChrome(t, [`--delay=Runtime.evaluate#0:${boundMs + 1500}`]),
      boundMs
    );
    const context = `${slow.stdout}\n${slow.stderr}`;
    assert.equal(slow.code, 0, context);
    assert.match(slow.stdout, READINESS);
    assert.ok(
      slow.elapsed <= baseline.elapsed + boundMs + SLACK_MS / 2,
      `${context}\nran ${slow.elapsed} ms; ${baseline.elapsed} ms unheld`
    );
    // The capture's calls after the bound name what spent it: the readiness check.
    const spent = slow.stdout
      .split('\n')
      .filter(line => /^\[FINDING\] CAPTURE_\w+ .* spent before /.test(line));
    assert.ok(spent.length > 0, context);
    for (const line of spent)
      assert.ok(
        line.includes(
          "by an unanswered Runtime.evaluate (the new tab's readiness check)"
        ),
        `${context}\n${line}`
      );
  }
);

/** captureResult over one runner stdout, as the adapter captured it. */
async function reply(command, stdoutText) {
  const directory = mkdtempSync(join(tmpdir(), 'octo-b26-reply-'));
  try {
    const file = name => join(directory, `${name}.txt`);
    writeFileSync(file('stdout'), stdoutText);
    writeFileSync(file('stderr'), '');
    const outputs = Object.fromEntries(
      ['stdout', 'stderr'].map(name => [
        name,
        { file: file(name), bytes: statSync(file(name)).size },
      ])
    );
    return await captureResult(
      { exitCode: 0 },
      outputs,
      directory,
      command,
      undefined,
      directory
    );
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

/** The tabs the fake Chrome on `port` has open. */
const openTabs = async port =>
  (await fetch(`http://127.0.0.1:${port}/json`)).json();

test(
  'a tab a check opened is kept by default and the reply says so; with closeTab it is closed',
  HANG,
  async t => {
    const port = await fakeChrome(t);
    const kept = await runOnNewTab(t, port, BOUND_MS);
    assert.equal(kept.code, 0, kept.stderr);
    const [tab] = await openTabs(port);
    assert.ok(tab, 'the tab was closed');
    const note = kept.stdout
      .split('\n')
      .filter(line => line.startsWith(`[NOTE] new tab ${tab.id} kept open`));
    assert.equal(note.length, 1, kept.stdout);
    const { warnings = [] } = await reply('check', kept.stdout);
    assert.ok(warnings.includes(note[0]), JSON.stringify(warnings));
    const closed = await runOnNewTab(t, port, BOUND_MS, []);
    assert.equal(closed.code, 0, closed.stderr);
    assert.deepEqual(
      (await openTabs(port)).map(open => open.id),
      [tab.id],
      'the second tab was not closed'
    );
    assert.doesNotMatch(closed.stdout, /^\[NOTE\] new tab /m);
  }
);
