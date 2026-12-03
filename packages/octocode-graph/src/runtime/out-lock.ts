// Per-result-directory serialization (in-process FIFO + cross-process lockfile) and UUID-unique atomic writes.
import { randomUUID } from 'node:crypto';
import {
  closeSync,
  existsSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  unlinkSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { canonicalizeTarget } from './contain.ts';

const LOCK_FILE = '.graph-write.lock';
const DEFAULT_LOCK_TIMEOUT_MS = 60_000;
const STALE_FALLBACK_MS = 5 * 60_000;
const SLEEP_BUF = new Int32Array(new SharedArrayBuffer(4));

const inProcessQueues = new Map<string, Promise<void>>();

function isProcessAlive(pid: number): boolean {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  if (pid === process.pid) return true;
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (
      error !== null &&
      typeof error === 'object' &&
      'code' in error &&
      error.code === 'EPERM'
    );
  }
}

interface LockMeta {
  pid: number;
  token: string;
  createdAt: number;
}

function readLockMeta(lockPath: string): LockMeta | null {
  try {
    const parsed: unknown = JSON.parse(readFileSync(lockPath, 'utf8'));
    if (
      parsed &&
      typeof parsed === 'object' &&
      typeof (parsed as LockMeta).pid === 'number' &&
      typeof (parsed as LockMeta).token === 'string' &&
      typeof (parsed as LockMeta).createdAt === 'number'
    ) {
      return parsed as LockMeta;
    }
  } catch {
    /* unreadable or mid-write */
  }
  return null;
}

function tryReclaimStaleLock(lockPath: string, now = Date.now()): boolean {
  const meta = readLockMeta(lockPath);
  if (meta) {
    if (isProcessAlive(meta.pid)) return false;
  } else {
    try {
      const st = statSync(lockPath);
      if (now - st.mtimeMs < STALE_FALLBACK_MS) return false;
    } catch {
      return true;
    }
  }
  // Atomic rename-to-trash prevents two waiters from deleting a newly acquired lock.
  const trash = `${lockPath}.stale.${process.pid}.${randomUUID()}`;
  try {
    renameSync(lockPath, trash);
  } catch {
    return false;
  }
  rmSync(trash, { force: true });
  return true;
}

function tryOpenLock(lockPath: string, token: string): boolean {
  let fd: number | undefined;
  try {
    fd = openSync(lockPath, 'wx', 0o600);
    const payload = Buffer.from(
      JSON.stringify({ pid: process.pid, token, createdAt: Date.now() }),
      'utf8'
    );
    let written = 0;
    while (written < payload.length) {
      written += writeSync(fd, payload, written, payload.length - written);
    }
    return true;
  } catch (error) {
    if (
      error &&
      typeof error === 'object' &&
      'code' in error &&
      error.code === 'EEXIST'
    ) {
      return false;
    }
    throw error;
  } finally {
    if (fd !== undefined) {
      try {
        closeSync(fd);
      } catch {
        /* ignore */
      }
    }
  }
}

function releaseLockFile(lockPath: string, token: string): void {
  const meta = readLockMeta(lockPath);
  if (meta && meta.token !== token) return;
  try {
    unlinkSync(lockPath);
  } catch {
    /* already removed */
  }
}

/** Collision-free temporary sibling path inside the target's directory. */
export function atomicTempPath(target: string): string {
  return `${target}.${process.pid}.${randomUUID()}.tmp`;
}

/** Writes `data` to a UUID-unique sibling `.tmp` file and atomically renames it over `target`. */
export function writeFileAtomicSync(
  target: string,
  data: string | Uint8Array,
  mode?: number
): void {
  mkdirSync(dirname(target), { recursive: true });
  const tmp = atomicTempPath(target);
  try {
    writeFileSync(tmp, data, mode !== undefined ? { mode } : undefined);
    renameSync(tmp, target);
  } catch (error) {
    rmSync(tmp, { force: true });
    throw error;
  }
}

/** Synchronous cross-process lock on `out` for synchronous writers (`proposeLink`, `wikiWrite`). */
export function withOutLockSync<T>(
  out: string,
  fn: () => T,
  timeoutMs = DEFAULT_LOCK_TIMEOUT_MS
): T {
  if (!existsSync(out)) return fn();
  const key = canonicalizeTarget(out);
  const lockPath = join(key, LOCK_FILE);
  const token = randomUUID();
  const deadline = Date.now() + timeoutMs;
  let delay = 5;
  while (!tryOpenLock(lockPath, token)) {
    if (tryReclaimStaleLock(lockPath)) continue;
    if (Date.now() >= deadline) {
      throw new Error(`Timed out waiting for graph write lock on ${out}`);
    }
    Atomics.wait(SLEEP_BUF, 0, 0, delay);
    delay = Math.min(delay * 2, 100);
  }
  try {
    return fn();
  } finally {
    releaseLockFile(lockPath, token);
  }
}

/** Asynchronous in-process FIFO + cross-process lockfile serialization on `out`. */
export async function withOutLock<T>(
  out: string,
  fn: () => Promise<T> | T,
  timeoutMs = DEFAULT_LOCK_TIMEOUT_MS
): Promise<T> {
  const key = canonicalizeTarget(out);
  const prev = inProcessQueues.get(key) ?? Promise.resolve();
  let releaseInProcess!: () => void;
  const gate = new Promise<void>(resolve => {
    releaseInProcess = resolve;
  });
  const chained = prev.then(() => gate);
  inProcessQueues.set(key, chained);

  await prev;
  try {
    if (!existsSync(key)) return await fn();
    const lockPath = join(key, LOCK_FILE);
    const token = randomUUID();
    const deadline = Date.now() + timeoutMs;
    let delay = 10;
    while (!tryOpenLock(lockPath, token)) {
      if (tryReclaimStaleLock(lockPath)) continue;
      if (Date.now() >= deadline) {
        throw new Error(`Timed out waiting for graph write lock on ${out}`);
      }
      await new Promise(resolve => setTimeout(resolve, delay));
      delay = Math.min(delay * 2, 150);
    }
    try {
      return await fn();
    } finally {
      releaseLockFile(lockPath, token);
    }
  } finally {
    releaseInProcess();
    if (inProcessQueues.get(key) === chained) {
      inProcessQueues.delete(key);
    }
  }
}
