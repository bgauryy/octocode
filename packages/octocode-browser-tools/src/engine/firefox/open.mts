// `open` / `cleanup` for browser "firefox": launch the host (Firefox + relay), record the port, stop both again.
import { spawn } from 'node:child_process';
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
import { removeDirWithRetry, waitForExit } from '../browser-process.mjs';
import { errorMessage } from '../error-message.mjs';
import {
  clearMatchingActiveSession,
  isolatedProfileNote,
  recordActiveSession,
  sessionFileIn,
  stateDirFor,
} from '../session-registry.mjs';
import { findFirefox } from './find-firefox.mjs';
import type { HostConfig, HostReady } from './host.mjs';
import { refuseOpenFlags } from './refusal.mjs';
import {
  firefoxProfileDir,
  firefoxSessionOn,
  liveFirefoxPid,
  liveHostPid,
  pidAlive,
  type FirefoxSession,
} from './registry.mjs';
import { connectBidi } from './bidi.mjs';
import { urlRefusal } from './url-policy.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const READY_TIMEOUT_MS = 150000;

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
        error: 'The Firefox host exited before Firefox was ready',
      };
    await new Promise(resolve => setTimeout(resolve, 200));
  }
  return {
    ok: false,
    error: `Firefox was not ready within ${READY_TIMEOUT_MS / 1000}s`,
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
 * Stops the host (which closes Firefox) and anything left of Firefox itself. A recorded pid is signalled only while
 * its command line is this session's host or Firefox: after a crash or reboot the pid may belong to another program.
 */
async function stopSession(
  session: Pick<FirefoxSession, 'pid' | 'firefoxPid' | 'profileDir' | 'port'>
) {
  const pids = [
    liveHostPid(session) ? session.pid : undefined,
    liveFirefoxPid(session) ? session.firefoxPid : undefined,
  ].filter((pid): pid is number => pid !== undefined);
  await Promise.all(pids.map(stopPid));
}

/** open with browser "firefox"; returns the exit code. */
export async function openFirefox(args: readonly string[]): Promise<number> {
  const refused = refuseOpenFlags(args);
  if (refused) return error(refused);
  const port = valueOf(args, '--port') ?? '9222';
  if (!/^\d+$/.test(port) || Number(port) < 1 || Number(port) > 65535)
    return error('--port needs a positive integer <= 65535');
  const url = valueOf(args, '--url');
  const urlProblem = url ? urlRefusal(url, 'open url') : undefined;
  if (urlProblem) return error(urlProblem);
  const visible =
    args.includes('--no-headless') ||
    args.includes('--visible') ||
    valueOf(args, '--headless') === 'false';
  const headless = !visible;
  const workspace = process.cwd();
  const stateDir = stateDirFor(workspace);
  const sessionFile = sessionFileIn(stateDir, port);
  let firefoxPath: string;
  try {
    firefoxPath = findFirefox();
  } catch (e) {
    return error(errorMessage(e));
  }
  if (args.includes('--dry-run'))
    return (
      out({
        status: 'DRY_RUN',
        browser: 'firefox',
        port,
        firefoxPath,
        headless,
        url,
      }),
      0
    );

  const existing = firefoxSessionOn(workspace, port);
  if (existing && liveHostPid(existing)) {
    const client = await connectBidi(existing.relayUrl).catch(() => undefined);
    if (client) {
      try {
        const tree = (await client.send('browsingContext.getTree')) as {
          contexts: { context: string }[];
        };
        if (url && tree.contexts[0])
          await client.send(
            'browsingContext.navigate',
            {
              context: tree.contexts[0].context,
              url,
              wait: 'complete',
            },
            30000
          );
        recordActiveSession(stateDir, {
          port,
          pid: existing.pid,
          wsUrl: '',
          reused: true,
          ...(tree.contexts[0] ? { targetId: tree.contexts[0].context } : {}),
        });
        out(readyPayload(existing, port, true, tree.contexts[0]?.context));
        return 0;
      } catch (e) {
        return error(
          `Firefox on port ${port} did not answer: ${errorMessage(e)}`
        );
      } finally {
        client.close();
      }
    }
    return error(
      `Port ${port} has a Firefox session that does not answer; run cleanup --port ${port} first.`
    );
  }
  if (existsSync(sessionFile))
    return error(
      `Port ${port} is already in use by another browser session; pass a free port or run cleanup --port ${port} first.`
    );

  const profileDir = firefoxProfileDir(stateDir, port);
  rmSync(profileDir, { recursive: true, force: true });
  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  const runDir = join(stateDir, `firefox-host-${randomUUID()}`);
  mkdirSync(runDir, { mode: 0o700 });
  const readyFile = join(runDir, 'ready.json');
  const configFile = join(runDir, 'config.json');
  const pidFile = join(runDir, 'firefox.pid');
  writeFileSync(
    configFile,
    JSON.stringify({
      firefoxPath,
      profileDir,
      port,
      headless,
      url,
      readyFile,
      pidFile,
    } satisfies HostConfig),
    { mode: 0o600 }
  );
  const host = spawn(
    process.execPath,
    [join(HERE, 'host.mjs'), configFile, profileDir],
    {
      detached: true,
      stdio: 'ignore',
    }
  );
  host.unref();
  if (!host.pid) {
    rmSync(runDir, { recursive: true, force: true });
    return error('Could not start the Firefox host process');
  }
  const ready = await waitReady(readyFile, host.pid);
  const spawnedFirefox = Number(readOptional(pidFile));
  rmSync(runDir, { recursive: true, force: true });
  if (!ready.ok) {
    // Stop Firefox before its profile goes: the host may be gone, but Firefox must not keep a deleted profile open.
    await stopSession({
      pid: host.pid,
      firefoxPid: spawnedFirefox || undefined,
      profileDir,
      port,
    });
    await removeDirWithRetry(profileDir).catch(() => false);
    return error(`Firefox did not start: ${ready.error}`);
  }
  const session: FirefoxSession = {
    browser: 'firefox',
    pid: host.pid,
    firefoxPid: ready.firefoxPid,
    port,
    profileDir,
    headless,
    isolated: true,
    startedAt: Date.now(),
    firefoxPath,
    version: ready.version,
    relayUrl: ready.relayUrl,
    sessionId: ready.sessionId,
  };
  writeFileSync(sessionFile, JSON.stringify(session), { mode: 0o600 });
  let contextId: string | undefined;
  const client = await connectBidi(session.relayUrl).catch(() => undefined);
  if (client) {
    try {
      const tree = (await client.send('browsingContext.getTree')) as {
        contexts: { context: string }[];
      };
      contextId = tree.contexts[0]?.context;
    } finally {
      client.close();
    }
  }
  recordActiveSession(stateDir, {
    port,
    pid: host.pid,
    wsUrl: '',
    reused: false,
    ...(contextId ? { targetId: contextId } : {}),
  });
  out(readyPayload(session, port, false, contextId));
  return 0;
}

const readyPayload = (
  session: FirefoxSession,
  port: string,
  reused: boolean,
  targetId?: string
) => ({
  status: 'BROWSER_READY',
  browser: `Firefox/${session.version ?? ''}`.replace(/\/$/, ''),
  engine: 'firefox',
  protocol: 'webdriver-bidi',
  port,
  reused,
  isolated: true,
  headless: session.headless,
  profileDir: session.profileDir,
  profileNote: isolatedProfileNote(session.headless, port),
  sessionFile: sessionFileIn(stateDirFor(process.cwd()), port),
  ...(targetId ? { targetId } : {}),
  supported:
    'tabs, wait, snapshot, screenshot, run (goto, reload, history, act, wait, extract, evaluate, screenshot, pdf, snapshot); everything else needs Chrome',
});

/** Whether a cleanup of `port` belongs to Firefox (its session file says so). */
export const isFirefoxPort = (workspace: string, port: string) =>
  firefoxSessionOn(workspace, port) !== undefined;

/** cleanup for a Firefox port: stop the host and Firefox, remove the profile and records. */
export async function cleanupFirefox(args: readonly string[]): Promise<number> {
  const port = valueOf(args, '--port') ?? '9222';
  const workspace = process.cwd();
  const stateDir = stateDirFor(workspace);
  const session = firefoxSessionOn(workspace, port);
  if (!session) return error(`No Firefox session recorded for port ${port}`);
  if (args.includes('--dry-run')) {
    out({
      status: 'CLEANUP_DRY_RUN',
      browser: 'firefox',
      port,
      pid: session.pid,
      wouldKill: liveHostPid(session) || liveFirefoxPid(session),
      profileDir: session.profileDir,
    });
    return 0;
  }
  await stopSession(session);
  let profileRemoved = true;
  try {
    await removeDirWithRetry(session.profileDir);
  } catch (e) {
    profileRemoved = false;
    process.stderr.write(
      `[BROWSER] Could not remove profile: ${errorMessage(e)}\n`
    );
  }
  rmSync(sessionFileIn(stateDir, port), { force: true });
  rmSync(join(stateDir, `firefox-refs-${port}.json`), { force: true });
  clearMatchingActiveSession(stateDir, port);
  out({
    status: 'CLEANED_UP',
    browser: 'firefox',
    port,
    pid: session.pid,
    profileRemoved,
    workspace,
  });
  return 0;
}
