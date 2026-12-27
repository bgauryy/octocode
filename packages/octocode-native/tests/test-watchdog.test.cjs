'use strict';

const assert = require('node:assert/strict');
const { spawn, spawnSync } = require('node:child_process');
const { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { test } = require('node:test');

const REPO = path.resolve(__dirname, '..', '..', '..');
/** A test temp root is a repo root or its short alias; never in the OS temp dir. */
function assertRepoRoot(root) {
  const home = process.env.HOME || require('node:os').homedir();
  const ok = [path.join(REPO, '.octocode', 'tmp', 't', 'rust'), path.join(home, '.octocode', 'tmp', 't') + path.sep].some(p => root.startsWith(p));
  assert.ok(ok, root);
  assert.ok(!root.startsWith(require('node:os').tmpdir() + path.sep) && !root.startsWith('/tmp/octocode-rust-test-'), root);
}
const leftovers = () => [require('node:os').tmpdir(), '/tmp'].flatMap(dir => {
  try { return require('node:fs').readdirSync(dir).filter(n => /^(octocode-rust-test-|octocode-engine-test-)/.test(n)).map(n => path.join(dir, n)); } catch { return []; }
});

const WATCHDOG = path.join(__dirname, '..', 'scripts', 'test-watchdog.cjs');
const { PIPE_DRAIN_MS, supervise } = require(WATCHDOG);
// With FAKE_TMPDIR_LOG set, it names its TMPDIR there and leaves what a killed test leaves. `leaves-a-helper` starts
// a helper that holds its stdout until it is killed, and names the helper's pid in FAKE_HELPER_PID.
const FAKE_RUN = [
  '#!/usr/bin/env node',
  "const fs = require('node:fs');",
  'if (process.env.FAKE_TMPDIR_LOG) {',
  '  fs.writeFileSync(process.env.FAKE_TMPDIR_LOG, process.env.TMPDIR);',
  "  fs.mkdirSync(process.env.TMPDIR + '/.tmpLEFT/locked', { recursive: true });",
  "  fs.writeFileSync(process.env.TMPDIR + '/.tmpLEFT/locked/file', 'x');",
  "  fs.chmodSync(process.env.TMPDIR + '/.tmpLEFT/locked', 0o000);",
  '}',
  "console.log('test slow has been running for over 60 seconds');",
  "if (process.argv[2] === 'finishes') console.log('test slow ... ok');",
  "if (process.argv[2] === 'hangs') setInterval(() => {}, 1000);",
  "else if (process.argv[2] === 'leaves-a-helper') {",
  "  const helper = require('node:child_process').spawn(process.execPath, ['-e', 'setInterval(() => {}, 2 ** 30)'], { stdio: ['ignore', 1, 'ignore'], detached: true });",
  '  helper.unref();',
  '  fs.writeFileSync(process.env.FAKE_HELPER_PID, String(helper.pid));',
  '  process.exit(Number(process.argv[3]));',
  '} else process.exit(Number(process.argv[3]));',
].join('\n');

function fixture(t) {
  const dir = mkdtempSync(path.join(tmpdir(), 'watchdog-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const fake = path.join(dir, 'fake-test-binary.cjs');
  writeFileSync(fake, FAKE_RUN, { mode: 0o755 });
  return { dir, fake, log: path.join(dir, 'tmpdir.log') };
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function run(t, ...args) {
  const { fake } = fixture(t);
  return spawnSync(process.execPath, [WATCHDOG, fake, ...args], {
    encoding: 'utf8',
    env: { ...process.env, OCTOCODE_TEST_STUCK_SECONDS: '1' },
  });
}

/** The test binary ran with a private TMPDIR under the repo's .octocode/tmp/t, gone once the watchdog exited. */
function assertRemovedRoot(log) {
  const root = readFileSync(log, 'utf8');
  assertRepoRoot(root);
  assert.deepEqual(leftovers(), [], 'nothing left in the OS temp dir');
  assert.equal(existsSync(root), false, `${root} removed`);
}

test('a test still unfinished past the wait fails the run and is named', t => {
  const result = run(t, 'hangs');
  assert.equal(result.status, 101);
  assert.match(result.stderr, /test-watchdog: slow is stuck/);
  assert.match(result.stdout, /test slow has been running/);
});

// The test drives the drain wait with node:test's mock timers: the helper holds the pipe until the test kills it, so
// `close` cannot end the run, and the binary's `exit` plus PIPE_DRAIN_MS must.
test('a helper left holding the output pipe does not hold the run', async t => {
  const { dir, fake } = fixture(t);
  const helperPidFile = path.join(dir, 'helper.pid');
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  const child = spawn(process.execPath, [fake, 'leaves-a-helper', '7'], {
    cwd: dir,
    env: { ...process.env, FAKE_HELPER_PID: helperPidFile },
    stdio: ['ignore', 'pipe', 'ignore'],
  });
  const ended = [];
  supervise(child, fake, code => ended.push(code), () => {});
  await new Promise(resolve => child.once('exit', resolve));
  const helper = Number(readFileSync(helperPidFile, 'utf8'));
  t.after(() => {
    if (alive(helper)) process.kill(helper, 'SIGKILL');
  });
  assert.ok(alive(helper), 'the helper still holds the output pipe');
  t.mock.timers.tick(PIPE_DRAIN_MS - 1);
  assert.deepEqual(ended, [], 'the last output gets PIPE_DRAIN_MS after the exit');
  t.mock.timers.tick(1);
  assert.deepEqual(ended, [7], 'then the run ends with the exit code');
  assert.ok(alive(helper), 'finished before the helper did');
});

test('a slow test that finishes leaves the output and exit code alone', t => {
  const result = run(t, 'finishes', '7');
  assert.equal(result.status, 7);
  assert.equal(result.stderr, '');
  assert.equal(result.stdout, 'test slow has been running for over 60 seconds\ntest slow ... ok\n');
});

test('each test binary gets its own temp root, removed after a pass, a failure and the stuck-test kill', { skip: process.platform === 'win32' }, t => {
  for (const [args, status] of [[['finishes', '0'], 0], [['finishes', '7'], 7], [['hangs'], 101]]) {
    const { fake, log } = fixture(t);
    const result = spawnSync(process.execPath, [WATCHDOG, fake, ...args], {
      encoding: 'utf8',
      env: { ...process.env, OCTOCODE_TEST_STUCK_SECONDS: '1', FAKE_TMPDIR_LOG: log },
    });
    assert.equal(result.status, status, `${args.join(' ')}: ${result.stderr}`);
    assertRemovedRoot(log);
  }
});

test('a signal to the watchdog stops the test binary and removes its temp root', { skip: process.platform === 'win32' }, async t => {
  const { fake, log } = fixture(t);
  const child = spawn(process.execPath, [WATCHDOG, fake, 'hangs'], { env: { ...process.env, FAKE_TMPDIR_LOG: log }, stdio: ['ignore', 'pipe', 'ignore'] });
  await new Promise(resolve => child.stdout.once('data', resolve));
  child.kill('SIGTERM');
  const status = await new Promise(resolve => child.on('close', resolve));
  assert.equal(status, 101);
  assertRemovedRoot(log);
});
