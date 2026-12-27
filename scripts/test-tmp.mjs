#!/usr/bin/env node
// Runs one test command with every temp file under <repo>/.octocode/tmp/t/<pkg>-<pid>,
// never the OS temp dir. When <repo> is too deep for Unix domain sockets (sockaddr_un),
// TMPDIR/TMP/TEMP point to a short <home>/.octocode/tmp/t/<hash>-<pid> symlink into that root.
// A process the run leaves working in the root (its cwd or a Unix socket there) gets SETTLE_MS
// to exit by itself; one still there after it is stopped and named on stderr.
// Usage, from a package directory: node ../../scripts/test-tmp.mjs <command> [args...]
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os, { constants } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
export const ENV_NAMES = [
  'TMPDIR',
  'TMP',
  'TEMP',
  ...(process.platform === 'darwin' ? ['MAC_CHROMIUM_TMPDIR'] : []),
];
export const socketPathMax = (platform = process.platform) =>
  platform === 'darwin' || platform.endsWith('bsd') ? 104 : 108;
export const SOCKET_PATH_MAX = socketPathMax();

const NAME_LENGTH = 8;
export const SHORT_PREFIX = 'octo-t-';
const GRACE_MS = 2000;
// A process the run started may still be on its way out when the command ends: Chrome's crash
// handler often leaves ~6 s after its browser. One still inside the root after this was left over.
const SETTLE_MS = 10_000;
const FORWARDED = ['SIGINT', 'SIGTERM', 'SIGHUP'];

/**
 * Bytes needed under TMPDIR for nested per-user/browser sockets plus trailing NUL: the serve tests bind
 * `/.tmpXXXXXX/octocode-<uid>/serve-<16 hex>.sock` (49 + len(uid) bytes, 50 + len(uid) with the NUL).
 */
export const socketReserve = (uid = 0) =>
  Math.max(53, 50 + Buffer.byteLength(String(uid)));

/** Null when `root` leaves enough sockaddr_un room, else a diagnostic naming the limit. */
export function socketProblem(root, uid = 0, max = SOCKET_PATH_MAX) {
  const reserve = socketReserve(uid);
  const bytes = Buffer.byteLength(root) + reserve;
  if (bytes <= max) return null;
  return (
    `test temp root ${root} takes ${bytes} bytes with socket subpath and NUL, ` +
    `over the ${max}-byte sockaddr_un limit (at most ${max - reserve} bytes allowed)`
  );
}

function shortNameFor(cwd, name) {
  return (
    name ||
    path
      .basename(cwd)
      .replace(/^octocode-/, '')
      .slice(0, NAME_LENGTH)
      .replace(/-+$/, '') ||
    'run'
  );
}

function hasVcsAncestor(dir) {
  let current = path.resolve(dir);
  for (;;) {
    if (
      fs.existsSync(path.join(current, '.git')) ||
      fs.existsSync(path.join(current, '.jj'))
    )
      return true;
    const parent = path.dirname(current);
    if (parent === current) return false;
    current = parent;
  }
}

/** Physical directory: <repo>/.octocode/tmp/t/<name>-<pid>; `name` defaults to the short package name of `cwd`. */
export function rootFor(repo, cwd, pid, name) {
  return path.join(
    repo,
    '.octocode',
    'tmp',
    't',
    `${shortNameFor(cwd, name)}-${pid}`
  );
}

/** Resolves physical `root`, `exposed` TMPDIR path, and any `problem` once. */
export function resolveTemp(
  repo,
  cwd,
  pid,
  {
    platform = process.platform,
    uid = platform === 'win32' ? 0 : process.getuid(),
    home = process.env.HOME || os.homedir(),
    name,
    shortDir = '/tmp',
    outsideRepo = false,
  } = {}
) {
  const shortName = shortNameFor(cwd, name);
  const tag = createHash('sha256')
    .update(name ? `${repo}\0${name}` : repo)
    .digest('hex')
    .slice(0, 6);
  if (outsideRepo) {
    // Rust walk/ignore/workspace tests canonicalize TMPDIR and walk filesystem
    // ancestors directly, so their physical root must sit outside any .git/.jj tree.
    const cleanHome =
      home && path.isAbsolute(home) && !hasVcsAncestor(home) ? home : null;
    const root = cleanHome
      ? path.join(cleanHome, '.octocode', 'tmp', 't', `${shortName}-${pid}`)
      : path.join(shortDir, `${SHORT_PREFIX}${tag}-${pid}`);
    if (platform === 'win32') return { root, exposed: root, problem: null };
    const max = socketPathMax(platform);
    const directProblem = socketProblem(root, uid, max);
    if (!directProblem) return { root, exposed: root, problem: null };
    const last = path.join(shortDir, `${SHORT_PREFIX}${tag}-${pid}`);
    if (!socketProblem(last, uid, max))
      return { root, exposed: last, problem: null };
    return { root, exposed: root, problem: directProblem };
  }
  const root = rootFor(repo, cwd, pid, name);
  if (platform === 'win32') return { root, exposed: root, problem: null };
  const max = socketPathMax(platform);
  const directProblem = socketProblem(root, uid, max);
  if (!directProblem) return { root, exposed: root, problem: null };
  if (home) {
    const alias = path.join(home, '.octocode', 'tmp', 't', `${tag}-${pid}`);
    if (!socketProblem(alias, uid, max))
      return { root, exposed: alias, problem: null };
  }
  // A very long $HOME: only a symlink beside the system root is short enough.
  const last = path.join(shortDir, `${SHORT_PREFIX}${tag}-${pid}`);
  if (!socketProblem(last, uid, max))
    return { root, exposed: last, problem: null };
  return { root, exposed: root, problem: directProblem };
}

// ESRCH means no such process; EPERM means it exists under another user, so it is alive.
export const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code !== 'ESRCH';
  }
};

/** Removes `<name>-<pid>` roots under `parent` whose pid is not alive (a SIGKILLed wrapper's leftovers). */
export function sweepDead(parent, isAlive = alive, prefix = '') {
  let entries;
  try {
    entries = fs.readdirSync(parent);
  } catch {
    return [];
  }
  const swept = [];
  for (const entry of entries) {
    if (!entry.startsWith(prefix)) continue;
    const match = /^.+-(\d+)$/.exec(entry);
    const pid = match ? Number(match[1]) : 0;
    if (!Number.isSafeInteger(pid) || pid <= 0 || isAlive(pid)) continue;
    const dir = path.join(parent, entry);
    try {
      fs.rmSync(dir, { recursive: true, force: true });
      swept.push(entry);
    } catch (error) {
      console.error(`test-tmp: stale ${dir} was not removed: ${error.message}`);
    }
  }
  return swept;
}

function canonicalPrefixes(dirs) {
  const prefixes = new Set();
  for (const dir of dirs) {
    prefixes.add(dir);
    for (const resolve of [
      () => fs.realpathSync(dir),
      () => path.join(fs.realpathSync(path.dirname(dir)), path.basename(dir)),
    ]) {
      try {
        prefixes.add(resolve());
      } catch {
        // target or parent not created yet
      }
    }
  }
  return [...prefixes];
}

/** Processes other than this one whose working directory or a Unix socket lies in `prefixes`. */
function processesInside(prefixes) {
  const inside = target =>
    prefixes.some(dir => target === dir || target.startsWith(dir + path.sep));
  const listed = spawnSync('lsof', ['-U', '-d', 'cwd', '-F', 'pn'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  const pids = new Set();
  let pid = null;
  for (const line of (listed.stdout ?? '').split('\n')) {
    if (line.startsWith('p')) pid = Number(line.slice(1));
    else if (
      line.startsWith('n') &&
      pid &&
      pid !== process.pid &&
      inside(line.slice(1))
    )
      pids.add(pid);
  }
  return [...pids];
}

const signalPid = (target, sig) => {
  try {
    process.kill(target, sig);
  } catch {
    // already exited
  }
};

/** Waits up to `ms` for every pid in `targets` to exit. */
function waitForExit(targets, ms) {
  const pause = new Int32Array(new SharedArrayBuffer(4));
  const deadline = Date.now() + ms;
  while (Date.now() < deadline && targets.some(alive))
    Atomics.wait(pause, 0, 0, 50);
}

/**
 * Stops what the run left working in `dirs`; returns `<pid> <command>` for each. A process already
 * on its way out (a browser's crash handler after its browser) gets SETTLE_MS to exit by itself
 * first: only what is still inside after that was left over.
 */
function stopProcessesInside(dirs) {
  if (process.platform === 'win32' || !fs.existsSync(dirs[0])) return [];
  const prefixes = canonicalPrefixes(dirs);
  const found = processesInside(prefixes);
  if (found.length === 0) return [];
  waitForExit(found, SETTLE_MS);
  // Read the command lines before any signal; a process ps no longer lists has exited by itself.
  const targets = commandLines(processesInside(prefixes));
  for (const pid of targets.keys()) signalPid(pid, 'SIGTERM');
  waitForExit([...targets.keys()], GRACE_MS);
  for (const pid of targets.keys()) if (alive(pid)) signalPid(pid, 'SIGKILL');
  return [...targets].map(([pid, command]) => `${pid} ${command}`);
}

/** The command line of each pid in `pids` that is still running, by pid. */
function commandLines(pids) {
  const commands = new Map();
  if (pids.length === 0) return commands;
  const listed = spawnSync(
    'ps',
    ['-ww', '-o', 'pid=', '-o', 'command=', '-p', pids.join(',')],
    { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }
  );
  // Without ps every pid still counts: it is stopped, only its command is unknown.
  if (listed.error)
    return new Map(
      pids.map(pid => [pid, `(command unknown: ${listed.error.message})`])
    );
  for (const line of (listed.stdout ?? '').split('\n')) {
    const match = /^\s*(\d+)\s+(.*)$/.exec(line);
    if (match) commands.set(Number(match[1]), match[2]);
  }
  return commands;
}

function unlock(dir) {
  fs.chmodSync(dir, 0o700);
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }))
    if (entry.isDirectory()) unlock(path.join(dir, entry.name));
}

export function removeRoot(root, exposed) {
  const dirs = root === exposed ? [root] : [root, exposed];
  const stopped = stopProcessesInside(dirs);
  if (stopped.length > 0)
    console.error(
      [
        `test-tmp: stopped ${stopped.length} leftover process(es) the run left in ${root}:`,
        ...stopped.map(entry => `test-tmp:   ${entry}`),
      ].join('\n')
    );
  if (exposed !== root) fs.rmSync(exposed, { recursive: true, force: true });
  try {
    try {
      fs.rmSync(root, { recursive: true, force: true });
    } catch {
      unlock(root);
      fs.rmSync(root, { recursive: true, force: true });
    }
    return true;
  } catch (error) {
    console.error(`test-tmp: ${root} was not removed: ${error.message}`);
    return false;
  }
}

/**
 * Resolves and creates the temp root (and its short symlink when needed) after sweeping the dead
 * ones; returns `{ root, exposed, problem }` as `resolveTemp`, creating nothing on a problem.
 */
export function prepareTemp(repo, cwd, pid, options = {}) {
  const resolved = resolveTemp(repo, cwd, pid, options);
  const { root, exposed, problem } = resolved;
  if (problem) return resolved;
  const rootParent = path.dirname(root);
  fs.mkdirSync(rootParent, { recursive: true, mode: 0o700 });
  sweepDead(
    rootParent,
    alive,
    rootParent === options.shortDir || rootParent === '/tmp' ? SHORT_PREFIX : ''
  );
  fs.rmSync(root, { recursive: true, force: true });
  fs.mkdirSync(root, { mode: 0o700 });
  if (!options.outsideRepo)
    fs.writeFileSync(path.join(root, 'package.json'), '{}\n');
  if (exposed !== root) {
    const parent = path.dirname(exposed);
    fs.mkdirSync(parent, { recursive: true, mode: 0o700 });
    sweepDead(parent, alive, parent === options.shortDir || parent === '/tmp' ? SHORT_PREFIX : '');
    fs.rmSync(exposed, { recursive: true, force: true });
    fs.symlinkSync(root, exposed, 'dir');
  }
  return resolved;
}

function spawnCommand(command, args, options) {
  if (process.platform !== 'win32') return spawn(command, args, options);
  const quote = arg =>
    /[\s"]/.test(arg) ? `"${arg.replaceAll('"', '\\"')}"` : arg;
  return spawn([command, ...args].map(quote).join(' '), {
    ...options,
    shell: true,
  });
}

function main(argv) {
  const [command, ...args] = argv;
  if (!command) {
    console.error('Usage: node scripts/test-tmp.mjs <command> [args...]');
    process.exit(2);
  }
  const { root, exposed, problem } = prepareTemp(
    REPO,
    process.cwd(),
    process.pid
  );
  if (problem) {
    console.error(`test-tmp: ${problem}`);
    process.exit(2);
  }

  const env = { ...process.env };
  for (const name of ENV_NAMES) env[name] = exposed;
  env.GIT_CEILING_DIRECTORIES = [
    ...new Set([
      path.dirname(exposed),
      path.dirname(root),
      process.env.GIT_CEILING_DIRECTORIES,
    ]),
  ]
    .filter(Boolean)
    .join(path.delimiter);

  const child = spawnCommand(command, args, { stdio: 'inherit', env });
  const forward = sig => child.kill(sig);
  for (const sig of FORWARDED) process.on(sig, forward);

  let started = true;
  child.once('error', error => {
    started = false;
    console.error(`test-tmp: cannot run ${command}: ${error.message}`);
  });
  child.once('close', (code, signal) => {
    for (const sig of FORWARDED) process.off(sig, forward);
    const removed = removeRoot(root, exposed);
    if (!started) process.exit(127);
    if (signal) {
      process.kill(process.pid, signal);
      process.exit(128 + (constants.signals[signal] ?? 0));
    }
    process.exit(code !== 0 ? (code ?? 1) : removed ? 0 : 1);
  });
}

if (import.meta.main) main(process.argv.slice(2));
