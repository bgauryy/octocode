// Machine-wide + workspace per-port browser lock so concurrent CLI, MCP and JS callers across
// any checkout on the host serialize tab-mutating commands per port while separate ports and
// offline readers run in parallel.
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { OCTOCODE_DIR, packageTmpDir } from './engine-io.mjs';
import {
  DEFAULT_PORT,
  recordedSessions,
  resolveOctocodeHome,
  stateDirFor,
} from './session-registry.mjs';

const HELD_ENV = 'OCTO_PORT_LOCK_HELD';
const UNINITIALIZED_STALE_MS = 2000;
const POLL_MS = 15;
const IDENTITY_CHECK_AFTER_MS = 5000;
const IDENTITY_CHECK_INTERVAL_MS = 1000;
const ENGINE_DIR = dirname(fileURLToPath(import.meta.url));

/** Default bounded wait before failing a contended port lock instead of deadlocking forever. */
export const DEFAULT_PORT_LOCK_TIMEOUT_MS = 60_000;

type LockOwner = {
  pid: number;
  token: string;
  startedAt: number;
  workspace?: string;
  command?: string;
};

type IdentityCheckState = { lastCheckMs: number };

const safeKey = (raw: string) =>
  /^[A-Za-z0-9_-]{1,32}$/.test(raw) ? raw : DEFAULT_PORT;

function resolveLockTimeoutMs(explicit?: number): number {
  if (explicit !== undefined && Number.isFinite(explicit) && explicit > 0) {
    return explicit;
  }
  const fromEnv = Number(process.env.OCTO_PORT_LOCK_TIMEOUT_MS);
  if (Number.isFinite(fromEnv) && fromEnv > 0) return fromEnv;
  return DEFAULT_PORT_LOCK_TIMEOUT_MS;
}

function readPosixCommandLine(pid: number): string | null | undefined {
  if (process.platform === 'win32') return undefined;
  try {
    const res = spawnSync('ps', ['-p', String(pid), '-o', 'command='], {
      encoding: 'utf8',
      timeout: 500,
    });
    if (res.error) return undefined;
    if (res.status !== 0) return null;
    const text = (res.stdout ?? '').trim();
    return text.length > 0 ? text : null;
  } catch {
    // Inside a restricted sandbox (`node --permission`), child_process is unavailable.
    return undefined;
  }
}

function commandMatchesOwner(cmdLine: string, owner: LockOwner): boolean {
  const lower = cmdLine.toLowerCase();
  if (owner.command && lower.includes(owner.command.toLowerCase())) return true;
  if (/\bnode(?:\.exe)?\b/.test(lower)) return true;
  return false;
}

function isOwnerAlive(
  owner: LockOwner,
  now: number,
  state: IdentityCheckState
): boolean {
  if (!Number.isSafeInteger(owner.pid) || owner.pid <= 0) return false;
  let eperm = false;
  try {
    process.kill(owner.pid, 0);
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code !== 'EPERM') return false;
    eperm = true;
  }

  // Verify PID command identity when the alive probe is ambiguous (EPERM from another UID
  // or a long-held lock whose PID may have been recycled by the OS).
  const needsIdentityCheck =
    eperm ||
    (owner.command !== undefined &&
      now - owner.startedAt > IDENTITY_CHECK_AFTER_MS &&
      now - state.lastCheckMs >= IDENTITY_CHECK_INTERVAL_MS);

  if (needsIdentityCheck) {
    state.lastCheckMs = now;
    const cmdLine = readPosixCommandLine(owner.pid);
    if (cmdLine === null) return false;
    if (cmdLine !== undefined && !commandMatchesOwner(cmdLine, owner)) {
      return false;
    }
  }
  return true;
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

function tryReclaimStale(
  lockDir: string,
  ownerFile: string,
  state: IdentityCheckState
) {
  const now = Date.now();
  const owner = readOwner(ownerFile);
  if (owner) {
    if (isOwnerAlive(owner, now, state)) return;
  } else {
    try {
      const stat = statSync(lockDir);
      if (now - stat.mtimeMs <= UNINITIALIZED_STALE_MS) return;
    } catch {
      // Another holder already released or replaced it.
      return;
    }
  }

  // Atomically rename the stale directory before removal so at most one contender reclaims it.
  const staleDir = `${lockDir}.stale.${process.pid}.${randomUUID()}`;
  try {
    renameSync(lockDir, staleDir);
  } catch {
    // Another contender already reclaimed or released the lock.
    return;
  }

  // Re-verify the moved directory does not belong to a fresh live holder that slipped in
  // between readOwner() and renameSync().
  const movedOwner = readOwner(join(staleDir, 'owner.json'));
  if (
    movedOwner &&
    movedOwner.token !== owner?.token &&
    isOwnerAlive(movedOwner, Date.now(), { lastCheckMs: 0 })
  ) {
    try {
      renameSync(staleDir, lockDir);
    } catch {
      // Another contender already created a new lock directory.
    }
    return;
  }

  try {
    rmSync(staleDir, { recursive: true, force: true });
  } catch {
    // Best effort cleanup of quarantined stale directory.
  }
}

/**
 * Resolves the machine-wide lock directory (`${OCTOCODE_HOME}/chrome-devtools/locks`) when running
 * from the real engine or when `OCTO_MACHINE_LOCK_DIR` is explicitly set; returns null if the host
 * home is read-only (for example inside an OS sandbox), falling back to the workspace lock directory.
 */
function resolveMachineLocksDir(): string | null {
  const explicit = process.env.OCTO_MACHINE_LOCK_DIR?.trim();
  const hasRealEngine = existsSync(join(ENGINE_DIR, 'cdp-runner.mjs'));
  if (!explicit && !hasRealEngine) return null;
  const candidate = explicit
    ? resolve(explicit)
    : join(resolveOctocodeHome(), 'chrome-devtools', 'locks');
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
  signal?: AbortSignal,
  timeoutMs?: number
): Promise<() => void> {
  const ownerFile = join(lockDir, 'owner.json');
  const maxWaitMs = resolveLockTimeoutMs(timeoutMs);
  const deadline = Date.now() + maxWaitMs;
  const identityState: IdentityCheckState = { lastCheckMs: 0 };

  for (;;) {
    signal?.throwIfAborted();
    try {
      mkdirSync(lockDir, { mode: 0o700 });
      const ownerTmp = join(
        lockDir,
        `owner.${process.pid}.${randomUUID()}.tmp`
      );
      writeFileSync(
        ownerTmp,
        JSON.stringify({
          pid: process.pid,
          token,
          startedAt: Date.now(),
          workspace,
          command: basename(process.execPath),
        }),
        { mode: 0o600 }
      );
      renameSync(ownerTmp, ownerFile);
      return () => {
        if (readOwner(ownerFile)?.token !== token) return;
        const releasingDir = `${lockDir}.released.${process.pid}.${randomUUID()}`;
        try {
          renameSync(lockDir, releasingDir);
          rmSync(releasingDir, { recursive: true, force: true });
        } catch {
          if (readOwner(ownerFile)?.token === token)
            rmSync(lockDir, { recursive: true, force: true });
        }
      };
    } catch (error) {
      const code = (error as NodeJS.ErrnoException).code;
      if (code === 'EACCES' || code === 'EPERM' || code === 'EROFS') {
        // Read-only sandbox boundary on machine home: skip this root, workspace lock still applies.
        return () => {};
      }
      if (code !== 'EEXIST') throw error;
      tryReclaimStale(lockDir, ownerFile, identityState);
      const remaining = deadline - Date.now();
      if (remaining <= 0) {
        const holder = readOwner(ownerFile);
        const holderNote = holder
          ? ` (held by pid ${holder.pid}${holder.workspace ? ` in ${holder.workspace}` : ''})`
          : '';
        throw Object.assign(
          new Error(
            `Timed out after ${maxWaitMs}ms waiting for browser port lock ${lockDir}${holderNote}`
          ),
          { code: 'ETIMEDOUT' }
        );
      }
      try {
        await sleep(Math.min(POLL_MS, remaining), undefined, { signal });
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
  workspace = process.cwd(),
  timeoutMs?: number
): Promise<T> {
  const key = safeKey(String(rawPort));
  if (isHeldByCurrentEnv(key)) return task();
  signal?.throwIfAborted();
  const dirs = lockDirsForPort(key, workspace);
  const token = randomUUID();
  const releases: (() => void)[] = [];
  try {
    for (const dir of dirs) {
      releases.push(
        await acquireSingleDir(dir, token, workspace, signal, timeoutMs)
      );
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
  workspace = process.cwd(),
  timeoutMs?: number
): Promise<T> {
  const ordered = [...new Set(ports.map(safeKey))].sort();
  const step = (index: number): Promise<T> =>
    index >= ordered.length
      ? task()
      : withPortLock(
          ordered[index],
          () => step(index + 1),
          signal,
          workspace,
          timeoutMs
        );
  return step(0);
}
