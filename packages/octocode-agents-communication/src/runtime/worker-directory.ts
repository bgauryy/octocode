/** Worker scratch directories live under `<octocodeHome>/tmp`, each stamped with its owner's pid so a crashed worker's leftovers can be swept. */
import { getOctocodeHome } from '@octocodeai/config';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { UNIX_SOCKET_PATH_MAX } from './native-io.js';

const PREFIX = 'octocode-worker-';
const MARKER = '.pid';
/** The longest name the managed Claude worker puts in its directory: its inbox socket must stay within the Unix path limit. */
const SOCKET_NAME = 'inbox.sock';
const SUFFIX_BYTES = 6;
/** A directory without a readable marker is only swept after this age, so one being created right now is never taken. */
const UNMARKED_GRACE_MS = 60_000;

export function workerRoot(): string {
  return join(getOctocodeHome(), 'tmp');
}

/** Signal 0 only tests existence: ESRCH means gone, EPERM means alive but owned by someone else. */
function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code !== 'ESRCH';
  }
}

function stale(directory: string): boolean {
  let text: string;
  try {
    text = readFileSync(join(directory, MARKER), 'utf8');
  } catch {
    try {
      return Date.now() - statSync(directory).mtimeMs > UNMARKED_GRACE_MS;
    } catch {
      return false;
    }
  }
  const pids = text.split(/\s+/).filter(Boolean).map(Number);
  return pids.length > 0 && pids.every(pid => Number.isInteger(pid) && pid > 0 && !alive(pid));
}

/** Removes `octocode-worker-*` directories whose recorded pids are all dead; returns the removed names. */
export function sweepWorkerDirectories(root: string = workerRoot()): string[] {
  let names: string[];
  try {
    names = readdirSync(root);
  } catch {
    return [];
  }
  const removed: string[] = [];
  for (const name of names) {
    if (!name.startsWith(PREFIX)) continue;
    const directory = join(root, name);
    if (!stale(directory)) continue;
    rmSync(directory, { recursive: true, force: true });
    removed.push(name);
  }
  return removed;
}

/**
 * Sweeps stale directories, then creates this worker's, stamped with the current pid. A home too deep for the worker's
 * socket (see SOCKET_NAME) falls back to `fallback`, the only way such a worker can run.
 */
export function createWorkerDirectory(root: string = workerRoot(), fallback: string = tmpdir()): string {
  const longest = Buffer.byteLength(join(root, `${PREFIX}${'x'.repeat(SUFFIX_BYTES)}`, SOCKET_NAME));
  const parent = longest <= UNIX_SOCKET_PATH_MAX ? root : fallback;
  mkdirSync(parent, { recursive: true });
  sweepWorkerDirectories(parent);
  const directory = mkdtempSync(join(parent, PREFIX));
  writeFileSync(join(directory, MARKER), String(process.pid));
  return directory;
}
