// `open` / `cleanup` for browser "firefox": launch the host (Firefox + relay), record the port, stop both again.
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
import { removeDirWithRetry, waitForExit } from '../browser-process.mjs';
import { errorMessage } from '../error-message.mjs';
import {
  clearMatchingActiveSession,
  clearSessionTmpState,
  ensureSessionTmpDir,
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
import { defaultPortKey } from '../port-lock.mjs';
import { octocodeOutputBase } from '../engine-io.mjs';
import { parseEmulation } from '../emulation-state.mjs';
import {
  applyEmulation,
  emulationPrefs,
  type Emulation,
} from './emulation.mjs';
import {
  importCookies,
  readBrowserCookies,
  SEED_LOCAL_STORAGE,
  stateFileInside,
  storageStatePath,
  writeStorageState,
  type CookieSpec,
} from './storage.mjs';
import { FfPage } from './page.mjs';
import type { BidiClient } from './bidi.mjs';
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

type OpenExtras = {
  emulation?: Emulation;
  cookies?: { spec: CookieSpec; file?: string; exportFile?: string };
};

/** Cookies and emulation of an open call: applied to the first tab before any navigation; the reply fields they add. */
async function applyOpenExtras(
  client: BidiClient,
  context: string | undefined,
  extras: OpenExtras,
  url: string | undefined,
  freshLaunch: boolean
): Promise<Record<string, unknown>> {
  const reply: Record<string, unknown> = {};
  if (!context) return reply;
  if (extras.emulation) {
    const report = await applyEmulation(client, context, extras.emulation, url);
    const prefKeys = Object.keys(emulationPrefs(extras.emulation));
    const prefNames = [
      ...(extras.emulation.colorScheme === undefined ? [] : ['colorScheme']),
      ...(extras.emulation.reducedMotion === undefined
        ? []
        : ['reducedMotion']),
    ];
    if (prefKeys.length && freshLaunch) report.applied.push(...prefNames);
    else if (prefKeys.length)
      report.warnings.push(
        `${prefNames.join(', ')} apply only when Firefox starts: cleanup and open again to change them`
      );
    reply.emulation = {
      applied: report.applied.map(key =>
        key === 'geolocation' ? 'geolocation: set' : key
      ),
      persistent: true,
      ...(report.warnings.length ? { warnings: report.warnings } : {}),
    };
  }
  if (extras.cookies) {
    const { spec, file, exportFile } = extras.cookies;
    let imported = {
      imported: 0,
      skipped: 0,
      domains: [] as string[],
      cookieNames: [] as string[],
    };
    let origins: {
      origin: string;
      localStorage: { name: string; value: string }[];
    }[] = [];
    if (file) {
      const result = await importCookies(client, spec, file);
      imported = result;
      origins = result.origins;
    }
    const warnings: string[] = [];
    let seeded = 0;
    let pageOrigin: string | undefined;
    try {
      pageOrigin = url ? new URL(url).origin : undefined;
    } catch {
      pageOrigin = undefined;
    }
    for (const entry of origins) {
      if (entry.origin === pageOrigin && url) {
        // localStorage belongs to the page origin: seed it once the page is there.
        await client.send(
          'browsingContext.navigate',
          { context, url, wait: 'complete' },
          30000
        );
        const page = new FfPage(client, context, () => Date.now() + 10000);
        await page.call(SEED_LOCAL_STORAGE, entry.localStorage);
        seeded += entry.localStorage.length;
      } else
        warnings.push(
          `localStorage of ${entry.origin} not restored: open with that origin as url to seed it`
        );
    }
    let exported: string | undefined;
    if (exportFile) {
      writeStorageState(exportFile, await readBrowserCookies(client));
      exported = exportFile;
    }
    reply.cookies = {
      imported: !spec.dryRun && imported.imported > 0,
      count: imported.imported,
      ...(imported.skipped ? { skipped: imported.skipped } : {}),
      ...(imported.domains.length ? { domains: imported.domains } : {}),
      ...(imported.cookieNames.length
        ? { cookieNames: imported.cookieNames }
        : {}),
      ...(seeded ? { localStorageEntries: seeded } : {}),
      ...(exported ? { exportStorageState: exported } : {}),
      ...(spec.dryRun ? { dryRun: true } : {}),
      ...(warnings.length ? { warnings } : {}),
    };
  }
  return reply;
}

/** The cookies and emulation of an open call, validated; a refusal is one message. */
function parseOpenExtras(
  args: readonly string[],
  workspace: string
): OpenExtras {
  const acknowledged = args.includes('--acknowledge');
  const extras: OpenExtras = {};
  const emulationText = valueOf(args, '--emulation');
  if (emulationText !== undefined)
    extras.emulation = parseEmulation(emulationText, { acknowledged });
  const cookiesText = valueOf(args, '--cookies');
  if (cookiesText !== undefined) {
    if (!acknowledged)
      throw new Error(
        "--cookies needs --acknowledge (acknowledge: true): importing cookies reads session secrets; only with the user's explicit consent"
      );
    let spec: unknown;
    try {
      spec = JSON.parse(cookiesText);
    } catch (e) {
      throw new Error(`Invalid --cookies JSON: ${errorMessage(e)}`, {
        cause: e,
      });
    }
    if (typeof spec !== 'object' || spec === null || Array.isArray(spec))
      throw new Error('--cookies expects a JSON object');
    const cookieSpec = spec as CookieSpec;
    const state = storageStatePath(cookieSpec);
    const base = octocodeOutputBase();
    extras.cookies = {
      spec: cookieSpec,
      ...(state ? { file: stateFileInside(state, workspace, base) } : {}),
      ...(cookieSpec.exportStorageState
        ? {
            exportFile: stateFileInside(
              cookieSpec.exportStorageState,
              workspace,
              base
            ),
          }
        : {}),
    };
    if (extras.cookies.file && !existsSync(extras.cookies.file))
      throw new Error(`storage-state file not found: ${state}`);
  }
  return extras;
}

/** open with browser "firefox"; returns the exit code. */
export async function openFirefox(args: readonly string[]): Promise<number> {
  const refused = refuseOpenFlags(args);
  if (refused) return error(refused);
  const port = valueOf(args, '--port') ?? '9222';
  if (!/^\d+$/.test(port) || Number(port) < 1 || Number(port) > 65535)
    return error('--port needs a positive integer <= 65535');
  let extras: OpenExtras;
  try {
    extras = parseOpenExtras(args, process.cwd());
  } catch (e) {
    return error(errorMessage(e));
  }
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
        port: Number(port),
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
        const extra = await applyOpenExtras(
          client,
          tree.contexts[0]?.context,
          extras,
          url,
          false
        );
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
        const sessionTmp = ensureSessionTmpDir(workspace, port, {
          fresh: false,
        });
        recordActiveSession(stateDir, {
          port,
          pid: existing.pid,
          wsUrl: '',
          reused: true,
          ...(tree.contexts[0] ? { targetId: tree.contexts[0].context } : {}),
        });
        out({
          ...readyPayload(
            existing,
            port,
            true,
            sessionTmp.relDir,
            tree.contexts[0]?.context
          ),
          ...extra,
        });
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
      // With cookies or emulation the first navigation waits until they are in place.
      url: extras.cookies || extras.emulation ? undefined : url,
      readyFile,
      pidFile,
      prefs: emulationPrefs(extras.emulation),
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
  const sessionTmp = ensureSessionTmpDir(workspace, port, { fresh: true });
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
  let extra: Record<string, unknown> = {};
  const client = await connectBidi(session.relayUrl).catch(() => undefined);
  if (client) {
    try {
      const tree = (await client.send('browsingContext.getTree')) as {
        contexts: { context: string }[];
      };
      contextId = tree.contexts[0]?.context;
      if (extras.cookies || extras.emulation) {
        extra = await applyOpenExtras(client, contextId, extras, url, true);
        if (url && contextId)
          await client.send(
            'browsingContext.navigate',
            { context: contextId, url, wait: 'complete' },
            30000
          );
      }
    } catch (e) {
      await stopSession(session);
      rmSync(sessionFile, { force: true });
      clearSessionTmpState(stateDir, port);
      await removeDirWithRetry(profileDir).catch(() => false);
      return error(`Firefox opened but ${errorMessage(e)}`);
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
  out({
    ...readyPayload(session, port, false, sessionTmp.relDir, contextId),
    ...extra,
  });
  return 0;
}

const readyPayload = (
  session: FirefoxSession,
  port: string,
  reused: boolean,
  sessionTmpDir: string,
  targetId?: string
) => ({
  status: 'BROWSER_READY',
  browser: `Firefox/${session.version ?? ''}`.replace(/\/$/, ''),
  engine: 'firefox',
  protocol: 'webdriver-bidi',
  port: Number(port),
  reused,
  isolated: true,
  headless: session.headless,
  profileDir: session.profileDir,
  sessionTmpDir,
  profileNote: isolatedProfileNote(session.headless, port),
  sessionFile: sessionFileIn(stateDirFor(process.cwd()), port),
  ...(targetId ? { targetId } : {}),
  supported:
    'tabs, wait, snapshot, screenshot, run (goto, reload, history, act, wait, extract, evaluate, screenshot, pdf, snapshot); everything else needs Chrome',
});

/** Whether a cleanup of `port` belongs to Firefox (its session file says so). */
export const isFirefoxPort = (workspace: string, port: string) =>
  firefoxSessionOn(workspace, port) !== undefined;

function runPruneDays(
  pruneDays: string | undefined,
  dryRun: boolean,
  workspace: string
): { ok: true; extra: Record<string, unknown> } | { ok: false; code: number } {
  if (!pruneDays) return { ok: true, extra: {} };
  if (!/^[1-9]\d*$/.test(pruneDays)) {
    return { ok: false, code: error('--prune-days needs a positive integer') };
  }
  const pruneScript = join(
    dirname(fileURLToPath(import.meta.url)),
    '../prune-artifacts.mjs'
  );
  const res = spawnSync(
    process.execPath,
    [
      pruneScript,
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

/** cleanup for a Firefox port: stop the host and Firefox, remove the profile and records. */
export async function cleanupFirefox(args: readonly string[]): Promise<number> {
  const workspace = process.cwd();
  const port = valueOf(args, '--port') ?? defaultPortKey(workspace);
  const dryRun = args.includes('--dry-run');
  const prune = runPruneDays(valueOf(args, '--prune-days'), dryRun, workspace);
  if (!prune.ok) return prune.code;
  const stateDir = stateDirFor(workspace);
  const session = firefoxSessionOn(workspace, port);
  if (!session) return error(`No Firefox session recorded for port ${port}`);
  if (dryRun) {
    out({
      status: 'CLEANUP_DRY_RUN',
      browser: 'firefox',
      port: Number(port),
      pid: session.pid,
      wouldKill: liveHostPid(session) || liveFirefoxPid(session),
      profileDir: session.profileDir,
      ...prune.extra,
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
  rmSync(join(stateDir, `firefox-groups-${port}.json`), { force: true });
  clearMatchingActiveSession(stateDir, port);
  clearSessionTmpState(stateDir, port);
  out({
    status: 'CLEANED_UP',
    browser: 'firefox',
    port: Number(port),
    pid: session.pid,
    profileRemoved,
    workspace,
    ...prune.extra,
  });
  return 0;
}
