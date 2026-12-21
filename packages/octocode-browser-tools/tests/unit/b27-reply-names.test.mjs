// B27: found by the round-10 retest.
// - R11-1: a paused worker that attached after dev-check's network monitor returned (while the
//   check did its own optional work: the WebMCP discovery, WebMCP.disable) was released, yet its
//   CAPTURE_NOT_AWAITED row was missing from the reply, dev-check.json and counts.unanswered: the
//   check read the capture's rows from the monitor's copy, made before that release. The capture's
//   setup owns every row (its own and the related-target observation's) and a reply reads them
//   when it is written.
// - R11-2: with connection.newTab, the runner's rows said "the run's bound was spent" while the
//   capture's rows then said "N ms left of the bound": two bounds (the run's readiness bound, the
//   recipe's *_TIMEOUT_MS; the capture's, which adds its window) under one name. Each row names its
//   bound.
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
  withEnv,
} from '../fixtures/capture-session.mjs';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const BOUND_MS = 1000;
const LATENCY_MS = 2;
const HANG = { timeout: 120000 };
const ROW = /^\[FINDING\] CAPTURE_(UNANSWERED|NOT_SENT|NOT_AWAITED) /;

test(
  'R11-1: a paused target released during dev-check’s own work after the monitor is named in its reply and counted once',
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
        {
          latencyMs: LATENCY_MS,
          // Turning auto-attach off is never answered: it spends the bound, and auto-attach stays
          // on. A worker then attaches paused as dev-check writes its WebMCP.disable, after the
          // monitor returned.
          silent: (method, params) =>
            method === 'Target.setAutoAttach' && params?.autoAttach === false,
          lateWorker: method => method === 'WebMCP.disable',
        },
        saved
      );
      await run(cdp);
      return {};
    });
    const report = saved.report;
    const context = `${lines.join('\n')}\n${JSON.stringify(report)}`;
    const disable = cdp.calls.findIndex(
      call => call.method === 'WebMCP.disable'
    );
    const resumes = cdp.calls.flatMap((call, index) =>
      call.method === 'Runtime.runIfWaitingForDebugger' &&
      call.sessionId === LATE_WORKER_SESSION
        ? [index]
        : []
    );
    // Released, after the monitor: as dev-check wrote its own cleanup.
    assert.equal(resumes.length, 1, context);
    assert.ok(disable >= 0 && resumes[0] > disable, context);
    const rows = (report.unanswered ?? []).filter(
      row =>
        row.method === 'Runtime.runIfWaitingForDebugger' &&
        row.sessionId === LATE_WORKER_SESSION
    );
    assert.equal(rows.length, 1, context);
    assert.equal(rows[0].phase, 'stop');
    assert.equal(rows[0].by, 'relatedTargets');
    assert.notEqual(rows[0].spentBy, undefined);
    assert.equal(
      lines.filter(
        line =>
          line.startsWith(
            '[FINDING] CAPTURE_NOT_AWAITED phase=stop method=Runtime.runIfWaitingForDebugger '
          ) && line.includes(` session=${LATE_WORKER_SESSION} `)
      ).length,
      1,
      context
    );
    // One count: dev-check.json's rows, its counts, the finding lines and the metric line agree.
    const total = report.unanswered.length;
    assert.equal(report.counts.unanswered, total, context);
    assert.equal(lines.filter(line => ROW.test(line)).length, total, context);
    assert.deepEqual(
      lines
        .filter(line => line.startsWith('[METRIC] '))
        .flatMap(line => [...line.matchAll(/ unanswered=(\d+)/g)])
        .map(match => Number(match[1])),
      [total],
      context
    );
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

/** network-events-check through the runner on a new tab it navigates to `url`; its stdout. */
async function runOnNewTab(t, port, url, env) {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-b27-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const child = spawn(
    process.execPath,
    [
      join(skill, 'dist/engine/cdp-runner.mjs'),
      join(skill, 'dist/engine/cdp-checks/network-events-check.mjs'),
      '--port',
      port,
      '--new-tab',
      url,
      '--keep-tab',
    ],
    { cwd, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] }
  );
  let stdout = '';
  let stderr = '';
  child.stdout.on('data', chunk => (stdout += chunk));
  child.stderr.on('data', chunk => (stderr += chunk));
  const code = await new Promise(resolve => child.once('exit', resolve));
  return { code, stdout, stderr };
}

/** The bounds a line names: each `the <qualifier> bound`, its qualifier ('' when bare). */
const boundsNamed = line =>
  [...line.matchAll(/\bthe ((?:[\w’']+ ){0,2})bound\b/g)].map(match =>
    match[1].trim()
  );

test(
  'R11-2: a reply names which bound each row means: the run’s readiness bound, or the capture’s (with its window)',
  HANG,
  async t => {
    const windowMs = 1500;
    // The readiness check is never answered: it spends the run's readiness bound, so the runner
    // does not send its navigation. The capture's bound adds the window, so the capture still sends
    // its setup; its navigation is never answered, in the time left of the capture's bound.
    const port = await fakeChrome(t, [
      '--hold=Runtime.evaluate#0,Page.navigate#0',
    ]);
    const run = await runOnNewTab(t, port, PAGE, {
      NETEVENTS_MS: String(windowMs),
      NETEVENTS_URL: PAGE,
      NETEVENTS_TIMEOUT_MS: String(BOUND_MS),
    });
    const context = `${run.stdout}\n${run.stderr}`;
    assert.equal(run.code, 0, context);
    const findings = run.stdout
      .split('\n')
      .filter(line => line.startsWith('[FINDING] '));
    const runner = findings.filter(line =>
      /^\[FINDING\] NEW_TAB_(LOAD|NAVIGATION)_UNCONFIRMED /.test(line)
    );
    const capture = findings.filter(line => ROW.test(line));
    assert.ok(
      runner.some(line =>
        / method=Page\.enable waitedMs=\d+ reason=not sent: /.test(line)
      ),
      context
    );
    assert.ok(
      capture.some(line => / ms left of the capture's bound/.test(line)),
      context
    );
    // Every bound a finding mentions is named: none is the bare "the bound" or "the run's bound".
    for (const line of findings)
      for (const name of boundsNamed(line))
        assert.ok(
          ["run's readiness", "capture's"].includes(name),
          `"the ${name} bound" in: ${line}\n${context}`
        );
    // What the runner waited within, or found spent, is its readiness bound; the capture's rows
    // never speak of it.
    for (const line of runner)
      assert.match(
        line,
        / reason=(no answer within|not sent:) the run's readiness bound \(\d+ ms from the run's start\)/
      );
    for (const line of capture)
      assert.ok(!boundsNamed(line).includes("run's readiness"), line);
  }
);
