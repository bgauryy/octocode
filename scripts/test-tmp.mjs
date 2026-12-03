#!/usr/bin/env node
// Runs one test command with every temp file under <repo>/.octocode/tmp/t/<pkg>-<pid>,
// never the OS temp dir. When <repo> is too deep for Unix domain sockets (sockaddr_un),
// TMPDIR/TMP/TEMP point to a short <home>/.octocode/tmp/t/<hash>-<pid> symlink into that root.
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
const GRACE_MS = 2000;
const FORWARDED = ['SIGINT', 'SIGTERM', 'SIGHUP'];

/** Bytes needed under TMPDIR for nested per-user/browser sockets plus trailing NUL. */
export const socketReserve = (uid = 0) =>
  Math.max(42, 39 + Buffer.byteLength(String(uid)));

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

/** Physical directory: <repo>/.octocode/tmp/t/<short-package>-<pid>. */
export function rootFor(repo, cwd, pid) {
  const name =
    path
      .basename(cwd)
      .replace(/^octocode-/, '')
      .slice(0, NAME_LENGTH)
      .replace(/-+$/, '') || 'run';
  return path.join(repo, '.octocode', 'tmp', 't', `${name}-${pid}`);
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
  } = {}
) {
  const root = rootFor(repo, cwd, pid);
  if (platform === 'win32') return { root, exposed: root, problem: null };
  const max = socketPathMax(platform);
  const directProblem = socketProblem(root, uid, max);
  if (!directProblem) return { root, exposed: root, problem: null };
  if (home) {
    const tag = createHash('sha256').update(repo).digest('hex').slice(0, 6);
    const alias = path.join(home, '.octocode', 'tmp', 't', `${tag}-${pid}`);
    if (!socketProblem(alias, uid, max))
      return { root, exposed: alias, problem: null };
  }
  return { root, exposed: root, problem: directProblem };
}

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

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

function stopProcessesInside(dirs) {
  if (process.platform === 'win32' || !fs.existsSync(dirs[0])) return 0;
  const prefixes = canonicalPrefixes(dirs);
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
  const signal = (target, sig) => {
    try {
      process.kill(target, sig);
    } catch {
      // already exited
    }
  };
  const targets = [...pids];
  targets.forEach(target => signal(target, 'SIGTERM'));
  const pause = new Int32Array(new SharedArrayBuffer(4));
  const deadline = Date.now() + GRACE_MS;
  while (Date.now() < deadline && targets.some(alive))
    Atomics.wait(pause, 0, 0, 50);
  targets.filter(alive).forEach(target => signal(target, 'SIGKILL'));
  return targets.length;
}

function unlock(dir) {
  fs.chmodSync(dir, 0o700);
  for (const entry of fs.readdirSync(dir, { withFileTypes: true }))
    if (entry.isDirectory()) unlock(path.join(dir, entry.name));
}

function removeRoot(root, exposed) {
  const dirs = root === exposed ? [root] : [root, exposed];
  const stopped = stopProcessesInside(dirs);
  if (stopped > 0)
    console.error(
      `test-tmp: stopped ${stopped} process(es) the run left in ${root}`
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
  const { root, exposed, problem } = resolveTemp(
    REPO,
    process.cwd(),
    process.pid
  );
  if (problem) {
    console.error(`test-tmp: ${problem}`);
    process.exit(2);
  }
  fs.mkdirSync(path.dirname(root), { recursive: true, mode: 0o700 });
  fs.rmSync(root, { recursive: true, force: true });
  fs.mkdirSync(root, { mode: 0o700 });
  fs.writeFileSync(path.join(root, 'package.json'), '{}\n');
  if (exposed !== root) {
    fs.mkdirSync(path.dirname(exposed), { recursive: true, mode: 0o700 });
    fs.rmSync(exposed, { recursive: true, force: true });
    fs.symlinkSync(root, exposed, 'dir');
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
