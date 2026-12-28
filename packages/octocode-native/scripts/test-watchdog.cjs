#!/usr/bin/env node
'use strict';

/**
 * The target runner of every libtest run: the libtest part of `test:rust` (CI)
 * and `cargo dev-test`. libtest has no per-test timeout, so a stuck test would
 * hold the run for good and read as slowness. libtest says when a test passes 60
 * seconds; a test still unfinished this long after that fails the run, by name.
 * `--test-threads=1` prints no such line, so it stays unguarded.
 *
 * The nextest part of `test:rust` (PROCESS_TESTS in rust-tests.cjs) kills a hung
 * test itself (.config/nextest.toml). OCTOCODE_TEST_STUCK_SECONDS overrides the wait.
 *
 * Each test binary runs with a private TMPDIR (test-tmpdir.cjs), removed when this
 * process exits, so a killed test's temp dirs do not outlive the run.
 */

const { spawn } = require('node:child_process');
const { testTmpdir } = require('./test-tmpdir.cjs');

/** Well past the slowest test seen with every test binary sharing one machine. */
const STUCK_SECONDS = 600;
/** After the test binary exited: time for its last output to arrive. */
const PIPE_DRAIN_MS = 2000;
const RUNNING = /^test (.+) has been running for over \d+ seconds$/;

const stuckAfterMs = (Number(process.env.OCTOCODE_TEST_STUCK_SECONDS) || STUCK_SECONDS) * 1000;

/**
 * Watches `child`, a test binary spawned with its stdout piped: passes that output to `write`, and calls `end` once,
 * with 101 when a test stays `stuckAfterMs` past libtest's slow-test line (the child is killed first), the child
 * cannot start or a signal ends it, else with its exit code. Time comes from the global timers and `Date`.
 */
function supervise(child, binary, end, write = chunk => process.stdout.write(chunk)) {
  const running = new Map();
  let partial = '';
  let drain;
  let ended = false;
  const done = code => {
    if (ended) return;
    ended = true;
    clearInterval(watch);
    clearTimeout(drain);
    end(code);
  };

  function read(line) {
    const started = RUNNING.exec(line);
    if (started) running.set(started[1], Date.now());
    else for (const name of running.keys()) if (line.startsWith(`test ${name} `)) running.delete(name);
  }

  child.stdout.on('data', chunk => {
    write(chunk);
    const lines = (partial + chunk).split('\n');
    partial = lines.pop();
    lines.forEach(read);
  });

  const watch = setInterval(() => {
    for (const [name, since] of running) {
      if (Date.now() - since < stuckAfterMs) continue;
      console.error(`test-watchdog: ${name} is stuck, ${stuckAfterMs / 1000}s past libtest's slow-test line; killing ${binary}`);
      child.kill('SIGKILL');
      done(101);
      return;
    }
  }, Math.min(stuckAfterMs, 5000));

  child.on('error', error => {
    console.error(`test-watchdog: ${binary}: ${error.message}`);
    done(101);
  });
  const finish = (code, signal) => done(signal ? 101 : code);
  child.on('close', finish);
  // `close` waits for the pipe, which a helper a test left behind may hold for good.
  child.on('exit', (code, signal) => {
    clearInterval(watch);
    drain = setTimeout(finish, PIPE_DRAIN_MS, code, signal);
  });
}

if (require.main === module) {
  const [binary, ...args] = process.argv.slice(2);
  const tmp = testTmpdir();
  const child = spawn(binary, args, { stdio: ['inherit', 'pipe', 'inherit'], env: { ...process.env, TMPDIR: tmp.dir } });
  // A signal goes to the test binary; its exit ends this process through process.exit, which removes the temp root.
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(signal, () => {
      if (child.exitCode === null && child.signalCode === null) child.kill(signal);
    });
  }
  supervise(child, binary, code => process.exit(code));
}

module.exports = { PIPE_DRAIN_MS, supervise };
