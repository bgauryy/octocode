// `open` / `cleanup` for browser "safari": launch the host (safaridriver + session), record the port, stop both again.
import { spawn, spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomUUID } from 'node:crypto';
import { waitForExit } from '../browser-process.mjs';
import { errorMessage } from '../error-message.mjs';
import { defaultPortKey } from '../port-lock.mjs';
import {
  clearMatchingActiveSession,
  clearSessionTmpState,
  ensureSessionTmpDir,
  recordActiveSession,
  stateDirFor,
} from '../session-registry.mjs';
import { findSafariDriver } from './find-safari.mjs';
import type { HostConfig, HostReady } from './host.mjs';
import { refuseOpenFlags, urlRefusal } from './refusal.mjs';
import {
  liveDriverPid,
  liveHostPid,
  pidAlive,
  safariRefsFile,
  safariSessionFile,
  safariSessionOn,
  type SafariSession,
} from './registry.mjs';
import { WebDriverSession } from './webdriver.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const READY_TIMEOUT_MS = 120000;

const out = (payload: Record<string, unknown>) =>
  process.stdout.write(`${JSON.stringify(payload)}\n`);
const error = (message: string) => {
  out({ status: 'ERROR', message });
  return 1;
};
function valueOf(args: readonly string[], flag: string): string | undefined {
  const at = args.indexOf(flag);
  return at >= 0 && args[at + 1] && !args[at + 1].startsWith('--')
    ? args[at + 1]
    : undefined;
}

function readOptional(file: string): string {
  try {
    return readFileSync(file, 'utf8').trim();
  } catch {
    return '';
  }
}

async function waitReady(
  readyFile: string,
  hostPid: number
): Promise<HostReady> {
  const start = Date.now();
  while (Date.now() - start < READY_TIMEOUT_MS) {
    if (existsSync(readyFile)) {
      try {
        return JSON.parse(readFileSync(readyFile, 'utf8')) as HostReady;
      } catch {
        // Half-written: read again.
      }
    }
    if (!pidAlive(hostPid))
      return {
        ok: false,
        error: 'The Safari host exited before the WebDriver session was ready',
      };
    await new Promise(resolve => setTimeout(resolve, 150));
  }
  return {
    ok: false,
    error: `Safari was not ready within ${READY_TIMEOUT_MS / 1000}s`,
  };
}

/** Signals a pid, then SIGKILLs it if it outlives the grace period. */
async function stopPid(pid: number) {
  try {
    process.kill(pid, 'SIGTERM');
  } catch {
    return;
  }
  if (await waitForExit(pid, 8000)) return;
  try {
    process.kill(pid, 'SIGKILL');
  } catch {
    // Already gone.
  }
  await waitForExit(pid, 2000);
}

/**
 * Closes the WebDriver session, then stops the host and the driver. A recorded pid is signalled only while its command
 * line is this session's host or driver: after a crash or reboot the pid may belong to another program.
 */
async function stopSession(session: SafariSession, workspace: string) {
  const hostLive = liveHostPid(session, workspace);
  const driverLive = liveDriverPid(session);
  if (driverLive)
    await new WebDriverSession(session.driverPort, session.sessionId)
      .deleteSession(3000)
      .catch(() => undefined);
  const pids = [
    hostLive ? session.hostPid : undefined,
    driverLive ? session.driverPid : undefined,
  ].filter((pid): pid is number => pid !== undefined);
  await Promise.all(pids.map(stopPid));
}

const readyPayload = (
  session: SafariSession,
  workspace: string,
  reused: boolean,
  sessionTmpDir: string,
  extra: Record<string, unknown> = {}
) => ({
  status: 'BROWSER_READY',
  browser: `Safari/${session.version ?? ''}`.replace(/\/$/, ''),
  engine: 'safari',
  protocol: 'webdriver',
  port: Number(session.port),
  reused,
  headless: false,
  hostPid: session.hostPid,
  driverPid: session.driverPid,
  sessionFile: safariSessionFile(stateDirFor(workspace), session.port),
  sessionTmpDir,
  ...extra,
  supported:
    'tabs, wait, snapshot, screenshot, run (goto, reload, history, act, wait, extract, evaluate, screenshot, pdf, snapshot); everything else needs Chrome',
});

/** open with browser "safari"; returns the exit code. */
export async function openSafari(args: readonly string[]): Promise<number> {
  const refused = refuseOpenFlags(args);
  if (refused) return error(refused);
  const port = valueOf(args, '--port') ?? '9222';
  if (!/^\d+$/.test(port) || Number(port) < 1 || Number(port) > 65535)
    return error('--port needs a positive integer <= 65535');
  const url = valueOf(args, '--url');
  const urlProblem = url ? urlRefusal(url, 'open url') : undefined;
  if (urlProblem) return error(urlProblem);
  const workspace = process.cwd();
  const stateDir = stateDirFor(workspace);
  const sessionFile = safariSessionFile(stateDir, port);
  let driverPath: string;
  try {
    driverPath = findSafariDriver();
  } catch (e) {
    return error(errorMessage(e));
  }
  if (args.includes('--dry-run')) {
    out({
      status: 'DRY_RUN',
      browser: 'safari',
      port: Number(port),
      driverPath,
      headless: false,
      url,
    });
    return 0;
  }

  const existing = safariSessionOn(workspace, port);
  if (existing && liveHostPid(existing, workspace)) {
    try {
      const wd = new WebDriverSession(
        existing.driverPort,
        existing.sessionId,
        existing.version
      );
      if (url) await wd.navigateTo(url, 30000);
      else await wd.getUrl(5000);
      const handle = await wd.getWindowHandle(5000);
      const sessionTmp = ensureSessionTmpDir(workspace, port, { fresh: false });
      recordActiveSession(stateDir, {
        port,
        pid: existing.hostPid,
        wsUrl: '',
        reused: true,
        targetId: handle,
      });
      out(
        readyPayload(existing, workspace, true, sessionTmp.relDir, {
          targetId: handle,
        })
      );
      return 0;
    } catch (e) {
      return error(
        `Safari on port ${port} did not answer: ${errorMessage(e)}; run cleanup --port ${port} first.`
      );
    }
  }
  if (existsSync(sessionFile) && !existing)
    return error(
      `Port ${port} has an unreadable Safari session record; run cleanup --port ${port} first.`
    );
  if (existing) await stopSession(existing, workspace);
  if (
    existsSync(join(stateDir, `cdp-session-${port}.json`)) &&
    !args.includes('--cleanup')
  )
    return error(
      `Port ${port} is already in use by another browser session; pass a free port or run cleanup --port ${port} first.`
    );

  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  const runDir = join(stateDir, `safari-host-${randomUUID()}`);
  mkdirSync(runDir, { mode: 0o700 });
  const readyFile = join(runDir, 'ready.json');
  const configFile = join(runDir, 'config.json');
  const pidFile = join(runDir, 'driver.pid');
  writeFileSync(
    configFile,
    JSON.stringify({ driverPath, readyFile, pidFile } satisfies HostConfig),
    { mode: 0o600 }
  );
  const host = spawn(
    process.execPath,
    [join(HERE, 'host.mjs'), configFile, `--safari-port=${port}`, stateDir],
    { detached: true, stdio: 'ignore' }
  );
  host.unref();
  if (!host.pid) {
    rmSync(runDir, { recursive: true, force: true });
    return error('Could not start the Safari host process');
  }
  const ready = await waitReady(readyFile, host.pid);
  const spawnedDriver = Number(readOptional(pidFile));
  rmSync(runDir, { recursive: true, force: true });
  if (!ready.ok) {
    // The host stops its driver itself; stop both here too when it could not.
    for (const pid of [host.pid, spawnedDriver || undefined])
      if (pid && pidAlive(pid)) await stopPid(pid);
    return error(`Safari did not start: ${ready.error}`);
  }
  const sessionTmp = ensureSessionTmpDir(workspace, port, { fresh: true });
  const session: SafariSession = {
    browser: 'safari',
    port,
    hostPid: host.pid,
    driverPid: ready.driverPid,
    driverPort: ready.driverPort,
    driverPath,
    sessionId: ready.sessionId,
    version: ready.version,
    startedAt: Date.now(),
  };
  writeFileSync(sessionFile, JSON.stringify(session), { mode: 0o600 });
  let targetId: string | undefined;
  try {
    const wd = new WebDriverSession(
      session.driverPort,
      session.sessionId,
      session.version
    );
    if (url) await wd.navigateTo(url, 60000);
    targetId = await wd.getWindowHandle(10000);
  } catch (e) {
    await stopSession(session, workspace);
    rmSync(sessionFile, { force: true });
    clearSessionTmpState(stateDir, port);
    return error(
      `Safari opened but ${url ? `could not load ${url}` : 'did not answer'}: ${errorMessage(e)}`
    );
  }
  recordActiveSession(stateDir, {
    port,
    pid: host.pid,
    wsUrl: '',
    reused: false,
    ...(targetId ? { targetId } : {}),
  });
  out(
    readyPayload(
      session,
      workspace,
      false,
      sessionTmp.relDir,
      targetId ? { targetId } : {}
    )
  );
  return 0;
}

/** Whether a cleanup of `port` belongs to Safari (its session file says so). */
export const isSafariPort = (workspace: string, port: string) =>
  safariSessionOn(workspace, port) !== undefined;

function runPruneDays(
  pruneDays: string | undefined,
  dryRun: boolean,
  workspace: string
): { ok: true; extra: Record<string, unknown> } | { ok: false; code: number } {
  if (!pruneDays) return { ok: true, extra: {} };
  if (!/^[1-9]\d*$/.test(pruneDays))
    return { ok: false, code: error('--prune-days needs a positive integer') };
  const res = spawnSync(
    process.execPath,
    [
      join(HERE, '../prune-artifacts.mjs'),
      '--max-age-days',
      pruneDays,
      ...(dryRun ? ['--dry-run'] : []),
    ],
    { cwd: workspace, encoding: 'utf8', timeout: 15000 }
  );
  if (res.status !== 0) return { ok: true, extra: {} };
  try {
    return { ok: true, extra: { pruned: JSON.parse(res.stdout.trim()) } };
  } catch {
    return { ok: true, extra: {} };
  }
}

/** cleanup for a Safari port: close the session, stop the host and the driver, remove the records. */
export async function cleanupSafari(args: readonly string[]): Promise<number> {
  const workspace = process.cwd();
  const port = valueOf(args, '--port') ?? defaultPortKey(workspace);
  const dryRun = args.includes('--dry-run');
  const prune = runPruneDays(valueOf(args, '--prune-days'), dryRun, workspace);
  if (!prune.ok) return prune.code;
  const stateDir = stateDirFor(workspace);
  const session = safariSessionOn(workspace, port);
  if (!session) return error(`No Safari session recorded for port ${port}`);
  if (dryRun) {
    out({
      status: 'CLEANUP_DRY_RUN',
      browser: 'safari',
      port: Number(port),
      hostPid: session.hostPid,
      driverPid: session.driverPid,
      wouldKill: liveHostPid(session, workspace) || liveDriverPid(session),
      ...prune.extra,
    });
    return 0;
  }
  await stopSession(session, workspace);
  rmSync(safariSessionFile(stateDir, port), { force: true });
  rmSync(safariRefsFile(stateDir, port), { force: true });
  clearMatchingActiveSession(stateDir, port);
  clearSessionTmpState(stateDir, port);
  out({
    status: 'CLEANED_UP',
    browser: 'safari',
    port: Number(port),
    hostPid: session.hostPid,
    driverPid: session.driverPid,
    workspace,
    ...prune.extra,
  });
  return 0;
}
