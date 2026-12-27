// Contract of scripts/test-tmp.mjs: one private temp root per test run under
// <repo>/.octocode/tmp/t/, handed to the command as TMPDIR/TMP/TEMP, removed when
// the run ends (pass, fail or signal), and exposed via a short home symlink or
// refused up front when sockaddr_un room is insufficient.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  ENV_NAMES,
  SHORT_PREFIX,
  SOCKET_PATH_MAX,
  prepareTemp,
  removeRoot,
  resolveTemp,
  rootFor,
  sweepDead,
  socketProblem,
  socketReserve,
} from './test-tmp.mjs';

const SCRIPT = fileURLToPath(new URL('./test-tmp.mjs', import.meta.url));
const REPO = path.dirname(path.dirname(SCRIPT));
const posix = process.platform !== 'win32';

function packageDir(t, name = 'octocode-probe') {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), 'test-tmp-'));
  t.after(() => fs.rmSync(base, { recursive: true, force: true }));
  const dir = path.join(base, name);
  fs.mkdirSync(dir);
  return dir;
}

function deepCheckout(t) {
  const deep = path.join(
    packageDir(t, 'octocode-deep'),
    'd'.repeat(SOCKET_PATH_MAX)
  );
  fs.mkdirSync(path.join(deep, 'scripts'), { recursive: true });
  const copy = path.join(deep, 'scripts', 'test-tmp.mjs');
  fs.copyFileSync(SCRIPT, copy);
  return { deep, copy, cwd: path.dirname(deep) };
}

const nodeEval = source => [process.execPath, '-e', source];
const runWrapper = (cwd, args, options = {}, script = SCRIPT) =>
  spawnSync(process.execPath, [script, ...args], {
    cwd,
    encoding: 'utf8',
    ...options,
  });

const REPORT = `
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
fs.writeFileSync(path.join(os.tmpdir(), 'left-behind.txt'), 'x');
const env = Object.fromEntries(${JSON.stringify(ENV_NAMES)}.map(name => [name, process.env[name]]));
console.log(JSON.stringify({ env, tmpdir: os.tmpdir(), realTmpdir: fs.realpathSync(os.tmpdir()), isDir: fs.statSync(os.tmpdir()).isDirectory() }));
`;

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test('the command gets a fresh root as TMPDIR, TMP and TEMP, removed once it passes', t => {
  const cwd = packageDir(t);
  const run = runWrapper(cwd, nodeEval(REPORT));
  assert.equal(run.status, 0, run.stderr);
  const seen = JSON.parse(run.stdout);
  const { root, exposed } = resolveTemp(REPO, cwd, run.pid);
  assert.equal(path.dirname(root), path.join(REPO, '.octocode', 'tmp', 't'));
  assert.equal(path.basename(root), `probe-${run.pid}`);
  for (const name of ENV_NAMES) assert.equal(seen.env[name], exposed, name);
  assert.equal(seen.tmpdir, exposed);
  assert.equal(
    seen.realTmpdir,
    path.join(
      fs.realpathSync(REPO),
      '.octocode',
      'tmp',
      't',
      `probe-${run.pid}`
    )
  );
  assert.equal(seen.isDir, true);
  assert.equal(fs.existsSync(exposed), false);
  assert.equal(fs.existsSync(root), false);
});

test('a script written to the root runs as in the OS temp dir: no repo package scope or git repository above it', t => {
  const cwd = packageDir(t);
  const probe = `
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
const { spawnSync } = require('node:child_process');
const script = path.join(os.tmpdir(), 'fake-tool');
fs.writeFileSync(script, "const { tmpdir } = require('node:os'); console.log('cjs');");
const cjs = spawnSync(process.execPath, [script], { encoding: 'utf8' });
const git = spawnSync('git', ['rev-parse', '--show-toplevel'], { cwd: os.tmpdir(), encoding: 'utf8' });
console.log(JSON.stringify({ cjs: cjs.stdout.trim() || cjs.stderr, git: git.error ? null : git.status }));
`;
  const run = runWrapper(cwd, nodeEval(probe));
  assert.equal(run.status, 0, run.stderr);
  const seen = JSON.parse(run.stdout);
  assert.equal(seen.cjs, 'cjs');
  if (seen.git !== null) assert.notEqual(seen.git, 0);
});

test('a failing command keeps its exit code and its root is still removed', t => {
  const cwd = packageDir(t);
  const run = runWrapper(cwd, nodeEval(`${REPORT}; process.exit(3)`));
  assert.equal(run.status, 3, run.stderr);
  assert.equal(fs.existsSync(JSON.parse(run.stdout).tmpdir), false);
});

test('a command that cannot start fails the run and leaves no root', t => {
  const cwd = packageDir(t);
  const run = runWrapper(cwd, [path.join(cwd, 'no-such-command')]);
  assert.notEqual(run.status, 0);
  assert.match(run.stderr, /no-such-command/);
  assert.equal(fs.existsSync(rootFor(REPO, cwd, run.pid)), false);
});

test('no command is a usage error', () => {
  const run = spawnSync(process.execPath, [SCRIPT], { encoding: 'utf8' });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /Usage/);
});

for (const signal of ['SIGTERM', 'SIGINT']) {
  test(
    `${signal} reaches the command; the root goes and the run dies of ${signal}`,
    { skip: !posix },
    async t => {
      const cwd = packageDir(t);
      const wrapper = spawn(
        process.execPath,
        [
          SCRIPT,
          ...nodeEval(
            `console.log(JSON.stringify({ pid: process.pid, tmpdir: require('node:os').tmpdir() })); setInterval(() => {}, 1000);`
          ),
        ],
        { cwd, stdio: ['ignore', 'pipe', 'inherit'] }
      );
      const started = await new Promise(resolve =>
        wrapper.stdout.once('data', chunk => resolve(JSON.parse(String(chunk))))
      );
      assert.equal(fs.existsSync(started.tmpdir), true);
      const exited = new Promise(resolve =>
        wrapper.once('exit', (code, sig) => resolve({ code, sig }))
      );
      wrapper.kill(signal);
      assert.deepEqual(await exited, { code: null, sig: signal });
      assert.equal(alive(started.pid), false);
      assert.equal(fs.existsSync(started.tmpdir), false);
    }
  );
}

test(
  'processes the run left working in the root are stopped and named before it goes',
  { skip: !posix },
  async t => {
    const cwd = packageDir(t);
    const strays = `
const { spawn } = require('node:child_process'), os = require('node:os'), path = require('node:path');
const stay = 'setInterval(() => {}, 1000)';
const inCwd = spawn(process.execPath, ['-e', stay], { cwd: os.tmpdir(), detached: true, stdio: 'ignore' });
inCwd.unref();
const sock = path.join(os.tmpdir(), 's.sock');
const onSocket = spawn(process.execPath, ['-e', "require('node:net').createServer().listen(process.argv[1], () => console.log('up'))", sock], { cwd: '/', detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
onSocket.unref();
onSocket.stdout.once('data', () => { onSocket.stdout.destroy(); console.log(JSON.stringify([inCwd.pid, onSocket.pid])); });
`;
    const run = runWrapper(cwd, nodeEval(strays));
    assert.equal(run.status, 0, run.stderr);
    const pids = JSON.parse(run.stdout);
    t.after(() =>
      pids.filter(alive).forEach(pid => process.kill(pid, 'SIGKILL'))
    );
    assert.deepEqual(pids.filter(alive), []);
    assert.match(run.stderr, /stopped 2 leftover process\(es\)/);
    for (const pid of pids)
      assert.match(
        run.stderr,
        new RegExp(`test-tmp: +${pid} ${RegExp.escape(process.execPath)} -e `),
        `stopped process ${pid} is named with its command`
      );
    assert.equal(fs.existsSync(rootFor(REPO, cwd, run.pid)), false);
  }
);

test(
  'a process still on its way out when the run ends exits by itself and is neither stopped nor named',
  { skip: !posix },
  t => {
    const cwd = packageDir(t);
    const leaving = `
const { spawn } = require('node:child_process'), os = require('node:os');
const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 300)'], { cwd: os.tmpdir(), detached: true, stdio: 'ignore' });
child.unref();
console.log(child.pid);
`;
    const run = runWrapper(cwd, nodeEval(leaving));
    assert.equal(run.status, 0, run.stderr);
    const pid = Number(run.stdout);
    t.after(() => alive(pid) && process.kill(pid, 'SIGKILL'));
    assert.equal(alive(pid), false);
    assert.doesNotMatch(run.stderr, /stopped/);
    assert.equal(fs.existsSync(rootFor(REPO, cwd, run.pid)), false);
  }
);

test('the root name keeps the package folder short: no octocode- prefix, a bounded length', () => {
  const short = rootFor('/r', '/r/packages/octocode-mcp', 7);
  assert.equal(short, path.join('/r', '.octocode', 'tmp', 't', 'mcp-7'));
  const long = path.basename(
    rootFor('/r', '/r/packages/octocode-agents-communication', 7)
  );
  assert.ok('agents-communication'.startsWith(long.slice(0, -'-7'.length)));
  assert.ok(long.length < 'agents-communication-7'.length);
});

test(
  'the socket check refuses one byte past sockaddr_un and accepts the longest root that fits',
  { skip: !posix },
  () => {
    const uid = process.getuid();
    const maxRoot = SOCKET_PATH_MAX - socketReserve(uid);
    const fits = `/${'r'.repeat(maxRoot - 1)}`;
    assert.equal(socketProblem(fits, uid), null);
    const problem = socketProblem(`${fits}r`, uid);
    assert.match(problem, new RegExp(`${SOCKET_PATH_MAX}`));
    assert.match(problem, /sockaddr_un/);
  }
);

test(
  'a deep checkout whose home fits sockaddr_un keeps files under <repo>/.octocode/tmp/t via a short symlink',
  { skip: !posix },
  t => {
    const { deep, copy, cwd } = deepCheckout(t);
    const run = runWrapper(cwd, nodeEval(REPORT), {}, copy);
    assert.equal(run.status, 0, run.stderr);
    const seen = JSON.parse(run.stdout);
    const root = rootFor(deep, cwd, run.pid);
    assert.equal(socketProblem(seen.tmpdir, process.getuid()), null);
    assert.equal(
      seen.realTmpdir,
      path.join(
        fs.realpathSync(cwd),
        path.basename(deep),
        '.octocode',
        'tmp',
        't',
        path.basename(root)
      )
    );
    assert.equal(fs.existsSync(seen.tmpdir), false);
    assert.equal(fs.existsSync(root), false);
  }
);

test(
  'a checkout and a home both too deep get a short /tmp symlink, removed with the root',
  { skip: !posix },
  t => {
    const { deep, copy, cwd } = deepCheckout(t);
    const run = runWrapper(
      cwd,
      nodeEval(REPORT),
      { env: { ...process.env, HOME: deep } },
      copy
    );
    assert.equal(run.status, 0, run.stderr);
    const seen = JSON.parse(run.stdout);
    assert.equal(socketProblem(seen.tmpdir, process.getuid()), null);
    assert.ok(
      seen.tmpdir.startsWith(path.join('/tmp', SHORT_PREFIX)),
      seen.tmpdir
    );
    assert.equal(fs.existsSync(seen.tmpdir), false, 'symlink removed');
  }
);

test('a checkout, a home and the short dir all too deep is refused before anything is created', t => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), 'test-tmp-deep-'));
  t.after(() => fs.rmSync(base, { recursive: true, force: true }));
  const long = path.join(base, 'x'.repeat(SOCKET_PATH_MAX));
  const resolved = resolveTemp(long, long, 1, {
    platform: 'linux',
    uid: 0,
    home: long,
    shortDir: long,
  });
  assert.match(resolved.problem, /sockaddr_un/);
  assert.equal(resolved.exposed, resolved.root);
  assert.equal(fs.existsSync(long), false);
});

test('the socket reserve covers a serve test socket for any uid', () => {
  // <TMPDIR>/.tmpXXXXXX/octocode-<uid>/serve-<16 hex>.sock plus NUL
  for (const uid of [0, 501, 1234567]) {
    const serve = `/.tmpXXXXXX/octocode-${uid}/serve-${'0'.repeat(16)}.sock`;
    assert.ok(socketReserve(uid) >= Buffer.byteLength(serve) + 1, String(uid));
  }
});

test('prepareTemp creates the root, a unique name per call, and sweeps dead roots', t => {
  const repo = fs.mkdtempSync(path.join(os.tmpdir(), 'test-tmp-prep-'));
  t.after(() => fs.rmSync(repo, { recursive: true, force: true }));
  const parent = path.join(repo, '.octocode', 'tmp', 't');
  fs.mkdirSync(path.join(parent, `old-${2 ** 22 + 777}`), { recursive: true });
  const one = prepareTemp(repo, repo, process.pid, { name: 'rust1' });
  const two = prepareTemp(repo, repo, process.pid, { name: 'rust2' });
  t.after(() => {
    removeRoot(one.root, one.exposed);
    removeRoot(two.root, two.exposed);
  });
  assert.notEqual(one.root, two.root);
  assert.ok(fs.existsSync(one.root) && fs.existsSync(two.root));
  assert.equal(fs.existsSync(path.join(parent, `old-${2 ** 22 + 777}`)), false);
});

test('outsideRepo keeps the physical root under <home>/.octocode/tmp/t with no package.json', t => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'th-'));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const created = prepareTemp(REPO, REPO, process.pid, {
    home,
    name: 'rust1',
    outsideRepo: true,
  });
  t.after(() => removeRoot(created.root, created.exposed));
  assert.equal(created.problem, null);
  assert.equal(
    created.root,
    path.join(home, '.octocode', 'tmp', 't', `rust1-${process.pid}`)
  );
  assert.equal(
    fs.existsSync(path.join(created.root, 'package.json')),
    false
  );
});

test('startup sweep removes roots of dead pids and keeps live ones and other names', t => {
  const parent = fs.mkdtempSync(path.join(os.tmpdir(), 'test-tmp-sweep-'));
  t.after(() => fs.rmSync(parent, { recursive: true, force: true }));
  const dead = 2 ** 22 + 12345;
  const names = {
    dead: `probe-${dead}`,
    self: `probe-${process.pid}`,
    parent: `probe-${process.ppid}`,
    zero: 'probe-0',
    plain: 'notes',
  };
  for (const name of Object.values(names))
    fs.mkdirSync(path.join(parent, name));
  const swept = sweepDead(parent, pid => pid !== dead);
  assert.deepEqual(swept, [names.dead]);
  assert.equal(fs.existsSync(path.join(parent, names.dead)), false);
  for (const key of ['self', 'parent', 'zero', 'plain'])
    assert.equal(fs.existsSync(path.join(parent, names[key])), true, key);
});
