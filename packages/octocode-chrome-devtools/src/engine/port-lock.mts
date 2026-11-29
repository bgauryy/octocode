// Machine-wide + workspace per-port browser lock so concurrent CLI, MCP and JS callers across
// any checkout on the host serialize tab-mutating commands per port while separate ports and
// offline readers run in parallel.
import { randomUUID } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { OCTOCODE_DIR, packageTmpDir } from './engine-io.mjs';
import {
  DEFAULT_PORT,
  recordedSessions,
  stateDirFor,
} from './session-registry.mjs';

const HELD_ENV = 'OCTO_PORT_LOCK_HELD';
const UNINITIALIZED_STALE_MS = 2000;
const POLL_MS = 15;
const ENGINE_DIR = dirname(fileURLToPath(import.meta.url));

type LockOwner = {
  pid: number;
  token: string;
  startedAt: number;
  workspace?: string;
};

const safeKey = (raw: string) =>
  /^[A-Za-z0-9_-]{1,32}$/.test(raw) ? raw : DEFAULT_PORT;

function isProcessAlive(pid: number): boolean {
  if (!Number.isSafeInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM';
  }
}

function readOwner(ownerFile: string): LockOwner | null {
  try {
    const parsed = JSON.parse(readFileSync(ownerFile, 'utf8'));
    if (
      parsed &&
      typeof parsed === 'object' &&
      typeof parsed.pid === 'number' &&
      typeof parsed.token === 'string'
    )
      return parsed as LockOwner;
    return null;
  } catch {
    return null;
  }
}

function tryReclaimStale(lockDir: string, ownerFile: string) {
  const owner = readOwner(ownerFile);
  if (owner) {
    if (!isProcessAlive(owner.pid))
      rmSync(lockDir, { recursive: true, force: true });
    return;
  }
  try {
    const stat = statSync(lockDir);
    if (Date.now() - stat.mtimeMs > UNINITIALIZED_STALE_MS)
      rmSync(lockDir, { recursive: true, force: true });
  } catch {
    // Another holder already released or replaced it.
  }
}

/**
 * Resolves the machine-wide lock directory (~/.octocode/chrome-devtools/locks) when running from
 * the real engine or when OCTO_MACHINE_LOCK_DIR is explicitly set; returns null if the host home
 * is read-only (for example inside an OS sandbox), falling back to the workspace lock directory.
 */
function resolveMachineLocksDir(): string | null {
  const explicit = process.env.OCTO_MACHINE_LOCK_DIR?.trim();
  const hasRealEngine = existsSync(join(ENGINE_DIR, 'cdp-runner.mjs'));
  if (!explicit && !hasRealEngine) return null;
  const candidate = explicit
    ? resolve(explicit)
    : join(
        resolve(
          process.env.OCTOCODE_HOME?.trim() || join(homedir(), '.octocode')
        ),
        'chrome-devtools',
        'locks'
      );
  try {
    mkdirSync(candidate, { recursive: true, mode: 0o700 });
    return candidate;
  } catch {
    return null;
  }
}

function lockDirsForPort(key: string, workspace: string): string[] {
  const machineLocks = resolveMachineLocksDir();
  if (machineLocks) {
    if (!existsSync(join(workspace, OCTOCODE_DIR))) {
      return [join(machineLocks, `port-${key}.lock`)];
    }
    const wsLocks = resolve(
      join(packageTmpDir(join(workspace, OCTOCODE_DIR)), 'locks')
    );
    mkdirSync(wsLocks, { recursive: true, mode: 0o700 });
    return [...new Set([machineLocks, wsLocks])]
      .sort()
      .map(root => join(root, `port-${key}.lock`));
  }
  const wsLocks = resolve(
    join(packageTmpDir(join(workspace, OCTOCODE_DIR)), 'locks')
  );
  mkdirSync(wsLocks, { recursive: true, mode: 0o700 });
  return [join(wsLocks, `port-${key}.lock`)];
}

export function defaultPortKey(workspace = process.cwd()): string {
  return recordedSessions(stateDirFor(workspace))[0]?.port ?? DEFAULT_PORT;
}

export function heldPortEnv(
  ports: readonly string[],
  baseEnv: NodeJS.ProcessEnv = process.env
): string {
  const existing = (baseEnv[HELD_ENV] ?? '')
    .split(',')
    .map(s => s.trim())
    .filter(Boolean);
  return [...new Set([...existing, ...ports.map(safeKey)])].sort().join(',');
}

function isHeldByCurrentEnv(key: string): boolean {
  return (process.env[HELD_ENV] ?? '')
    .split(',')
    .map(s => s.trim())
    .includes(key);
}

async function acquireSingleDir(
  lockDir: string,
  token: string,
  workspace: string,
  signal?: AbortSignal
): Promise<() => void> {
  const ownerFile = join(lockDir, 'owner.json');
  for (;;) {
    signal?.throwIfAborted();
    try {
      mkdirSync(lockDir, { mode: 0o700 });
      writeFileSync(
        ownerFile,
        JSON.stringify({
          pid: process.pid,
          token,
          startedAt: Date.now(),
          workspace,
        }),
        { mode: 0o600 }
      );
      return () => {
        if (readOwner(ownerFile)?.token === token)
          rmSync(lockDir, { recursive: true, force: true });
      };
    } catch (error) {
      const code = (error as NodeJS.ErrnoException).code;
      if (code === 'EACCES' || code === 'EPERM' || code === 'EROFS') {
        // Read-only sandbox boundary on machine home: skip this root, workspace lock still applies.
        return () => {};
      }
      if (code !== 'EEXIST') throw error;
      tryReclaimStale(lockDir, ownerFile);
      try {
        await sleep(POLL_MS, undefined, { signal });
      } catch {
        signal?.throwIfAborted();
      }
    }
  }
}

export async function withPortLock<T>(
  rawPort: string | number,
  task: () => Promise<T>,
  signal?: AbortSignal,
  workspace = process.cwd()
): Promise<T> {
  const key = safeKey(String(rawPort));
  if (isHeldByCurrentEnv(key)) return task();
  signal?.throwIfAborted();
  const dirs = lockDirsForPort(key, workspace);
  const token = randomUUID();
  const releases: (() => void)[] = [];
  try {
    for (const dir of dirs) {
      releases.push(await acquireSingleDir(dir, token, workspace, signal));
    }
    return await task();
  } finally {
    for (const release of releases.reverse()) release();
  }
}

export async function withPortLocks<T>(
  ports: readonly string[],
  task: () => Promise<T>,
  signal?: AbortSignal,
  workspace = process.cwd()
): Promise<T> {
  const ordered = [...new Set(ports.map(safeKey))].sort();
  const step = (index: number): Promise<T> =>
    index >= ordered.length
      ? task()
      : withPortLock(ordered[index], () => step(index + 1), signal, workspace);
  return step(0);
}
