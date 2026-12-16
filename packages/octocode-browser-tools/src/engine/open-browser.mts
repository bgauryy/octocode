#!/usr/bin/env node

import { stopProxyFor } from './cdp-proxy.mjs';
import { connectCDP } from './cdp-connection.mjs';
import { execFileSync, spawn, spawnSync } from 'child_process';
import { platform } from 'os';
import { randomBytes } from 'crypto';
import { pipeHostFileIn, readPipeHost } from './chrome-host-client.mjs';
import { dirname, join } from 'path';
import { fileURLToPath } from 'url';
import {
  closeSync,
  existsSync,
  openSync,
  readFileSync,
  writeFileSync,
  rmSync,
  mkdirSync,
} from 'fs';
import { propagateOctocodeEnv } from './octocode-config.mjs';
import { browserMajorVersion, planRealProfile } from './real-profile.mjs';
import { flagArgs } from './cli-flags.mjs';
import { openSelectedTab } from './open-tab.mjs';
import { disposeAllGroupContexts, registerTabsInGroup } from './group-tabs.mjs';
import {
  DEFAULT_OCTOCODE_GROUP,
  GROUP_NAME_PATTERN,
} from './visual-tab-group.mjs';
import {
  activateDefaultBrowserApp,
  bridgeStateFile,
  discoverDefaultBrowser,
  ensureDefaultBrowserBridge,
  hasLiveDefaultBrowserBridge,
  stopDefaultBrowserBridge,
} from './default-browser-bridge.mjs';
import { defaultPortKey } from './port-lock.mjs';
import { attachRefusal, devtoolsReachRefusal } from './attach-consent.mjs';
import { browserEndpoint } from './cdp-runner-guard.mjs';
import {
  normalizeOrigin,
  originAndPath,
  originViolation,
  readSessionMeta,
  removeSessionMeta,
  updateSessionMeta,
} from './session-meta.mjs';
import { chromeEndpoint } from './cdp-runner-targets.mjs';
import { probeWebMcpOnce } from './cdp-checks/webmcp-observer.mjs';
import { OPEN_BROWSER_HELP } from './open-browser-help.mjs';
import {
  applyStoredLocalStorage,
  emulationReply,
  parseEmulation,
  removeStoredLocalStorage,
  type Emulation,
} from './emulation-state.mjs';
import { errorMessage } from './error-message.mjs';
import {
  parseRemoteUrl,
  redactRemoteUrl,
  scrubRemote,
} from './remote-browser.mjs';
import { urlSchemeRefusal } from './cdp-policy.mjs';
import { cleanupFirefox, isFirefoxPort, openFirefox } from './firefox/open.mjs';
import { cleanupSafari, isSafariPort, openSafari } from './safari/open.mjs';
import {
  findChrome,
  removeDirWithRetry,
  waitForExit,
} from './browser-process.mjs';
import {
  discoverListenerSession,
  processMatchesTrackedSession,
} from './browser-session.mjs';
import {
  checkRunning,
  clearMatchingActiveSession,
  clearSessionTmpState,
  ensureSessionTmpDir,
  sessionTmpRelDir,
  profileDirIn,
  readSession,
  removeMachineSession,
  sessionFileIn,
  stateDirFor,
  isolatedProfileNote,
  recordActiveSession,
  writeMachineSession,
} from './session-registry.mjs';
import {
  appliedLaunchFlags,
  chromeLaunchArgs,
  effectiveProxy,
  isNoSandboxFailure,
  launchFeatures,
  validateChromeFlags,
  NO_SANDBOX_HINT,
  loadProxyConfig,
} from './browser-launch-config.mjs';

const argv = process.argv.slice(2);
const { getArg, hasFlag } = flagArgs(argv);
// getArg returns the default whenever the flag has no value, so these are never undefined.

if (hasFlag('--help') || hasFlag('-h')) {
  console.log(OPEN_BROWSER_HELP);
  process.exit(0);
}

// browser "firefox" has its own engine path (WebDriver BiDi); a cleanup follows the browser the port recorded.
const BROWSER = getArg('--browser', 'chrome');
if (BROWSER !== 'chrome' && BROWSER !== 'firefox' && BROWSER !== 'safari') {
  console.log(
    JSON.stringify({
      status: 'ERROR',
      message: `--browser needs chrome, firefox or safari, got ${BROWSER}`,
    })
  );
  process.exit(1);
}
const CLEANUP = hasFlag('--cleanup');
const PORT = hasFlag('--port')
  ? getArg('--port', '9222')
  : CLEANUP
    ? defaultPortKey(process.cwd())
    : '9222';
if (BROWSER === 'firefox' || (CLEANUP && isFirefoxPort(process.cwd(), PORT)))
  process.exit(
    CLEANUP
      ? await cleanupFirefox(
          hasFlag('--port') ? argv : [...argv, '--port', PORT]
        )
      : await openFirefox(argv)
  );
if (BROWSER === 'safari' || (CLEANUP && isSafariPort(process.cwd(), PORT)))
  process.exit(
    CLEANUP
      ? await cleanupSafari(
          hasFlag('--port') ? argv : [...argv, '--port', PORT]
        )
      : await openSafari(argv)
  );
const PROFILE = getArg('--profile', 'Default');
const URL_ARG = getArg('--url', '');
const REAL_PROFILE = hasFlag('--profile');
const DEFAULT_BROWSER = hasFlag('--default-browser');
const ATTACH = hasFlag('--attach');
// The remote browser URL usually holds an API key: it arrives on stdin (`--remote -`), never in argv.
const REMOTE = hasFlag('--remote');
const REMOTE_URL = REMOTE
  ? getArg('--remote', '-') === '-'
    ? readFileSync(0, 'utf8').trim()
    : getArg('--remote', '')
  : '';
const EXPLICIT_VISIBLE =
  hasFlag('--no-headless') ||
  hasFlag('--visible') ||
  (hasFlag('--headless') && getArg('--headless', 'true') === 'false');
const EXPLICIT_HEADLESS =
  hasFlag('--headless') && getArg('--headless', 'true') !== 'false';
// Default is headless for isolated automation; defaultBrowser / real profile / attach are non-headless unless requested.
const HEADLESS = EXPLICIT_VISIBLE
  ? false
  : EXPLICIT_HEADLESS
    ? true
    : !(REAL_PROFILE || DEFAULT_BROWSER || ATTACH || REMOTE);
const DRY_RUN = hasFlag('--dry-run');
const CHROME_PATH = getArg('--chromePath', '');
const WINDOW_SIZE = getArg('--windowSize', HEADLESS ? '1280x720' : '');
const ENABLE_FEATURES = getArg('--enableFeatures', '');
const DISABLE_FEATURES = getArg('--disableFeatures', '');
const BLINK_FEATURES = getArg('--blinkFeatures', '');
const CHROME_FLAGS = getArg('--chrome-flags', '')
  .split(',')
  .map(flag => flag.trim())
  .filter(Boolean);
const USER_AGENT = getArg('--userAgent', '');
const PROXY_SERVER = getArg('--proxyServer', '');
const PROXY_BYPASS_LIST = getArg('--proxyBypassList', '');
const PROXY_PAC_URL = getArg('--proxyPacUrl', '');
const CONFIG_PATH = getArg('--config', '');
const ACKNOWLEDGE = hasFlag('--acknowledge');
const NO_SANDBOX = hasFlag('--no-sandbox');
const ALLOW_ORIGIN_ARG = getArg('--allow-origin', '');
const HAS_GROUP = hasFlag('--group');
const NO_GROUP = hasFlag('--no-group');
const RAW_GROUP = getArg('--group', DEFAULT_OCTOCODE_GROUP);
const HAS_COOKIES = hasFlag('--cookies');
const COOKIES_RAW = getArg('--cookies', '');
const PRUNE_DAYS = getArg('--prune-days', '');
const GROUP_NAME = NO_GROUP
  ? ''
  : HAS_GROUP
    ? !RAW_GROUP || RAW_GROUP === 'true'
      ? DEFAULT_OCTOCODE_GROUP
      : RAW_GROUP
    : HAS_COOKIES || REAL_PROFILE || DEFAULT_BROWSER
      ? DEFAULT_OCTOCODE_GROUP
      : '';
const ENGINE_DIR = dirname(fileURLToPath(import.meta.url));

function runPruneIfRequested(): Record<string, unknown> {
  if (!CLEANUP || !PRUNE_DAYS) return {};
  if (!/^[1-9]\d*$/.test(PRUNE_DAYS)) {
    err('--prune-days needs a positive integer');
  }
  const pruneRes = spawnSync(
    process.execPath,
    [
      join(ENGINE_DIR, 'prune-artifacts.mjs'),
      '--max-age-days',
      PRUNE_DAYS,
      ...(DRY_RUN ? ['--dry-run'] : []),
    ],
    { cwd: process.cwd(), encoding: 'utf8', timeout: 15000 }
  );
  if (pruneRes.status !== 0) return {};
  try {
    return { pruned: JSON.parse(pruneRes.stdout.trim()) };
  } catch {
    return {};
  }
}

function ok(payload: Record<string, unknown>) {
  // The browser reported ready is the one the caller chose (launched, or attached with consent):
  // later calls on this port act on it without asking again, and on no other launch.
  // A browser another workspace owns gets no state here; its owner's state already admits it.
  const endpoint =
    payload.status === 'BROWSER_READY' &&
    !(typeof payload.workspace === 'string' && payload.workspace !== WORKSPACE)
      ? browserEndpoint(payload.wsUrl)
      : undefined;
  if (endpoint)
    updateSessionMeta(PORT, { browserEndpoint: endpoint }, WORKSPACE);
  console.log(JSON.stringify({ ...payload, ...runPruneIfRequested() }));
}
function err(message: string): never {
  console.log(
    JSON.stringify({
      status: 'ERROR',
      message: scrubRemote(message, REMOTE_URL),
    })
  );
  process.exit(1);
}

// PORT names the session file and the profile directory that cleanup deletes.
if (!/^\d+$/.test(PORT) || Number(PORT) < 1 || Number(PORT) > 65535)
  err('--port needs a positive integer <= 65535');
const PORT_NUMBER = Number(PORT);

propagateOctocodeEnv({ cwd: process.cwd(), trusted: true });

// Every isolated profile and session file lives at
// <workspace>/.octocode/octocode-browser-tools/tmp/browser-state/, keyed by port.
const WORKSPACE = process.cwd();
const CHROME_STATE_DIR = stateDirFor(WORKSPACE);
const SESSION_FILE = sessionFileIn(CHROME_STATE_DIR, PORT);
const HEADLESS_PROFILE_DIR = profileDirIn(CHROME_STATE_DIR, PORT);

function writeSession(pid: number | undefined, wsUrl?: string) {
  const payload = {
    pid,
    port: PORT,
    profileDir: HEADLESS_PROFILE_DIR,
    headless: HEADLESS,
    isolated: usingIsolatedProfile,
    startedAt: Date.now(),
    chromePath: chromePath ?? undefined,
    wsUrl,
  };
  writeFileSync(SESSION_FILE, JSON.stringify(payload), { mode: 0o600 });
  if (pid !== undefined && usingIsolatedProfile) {
    writeMachineSession(PORT, { ...payload, pid });
  }
}

function killChromeTree(pid: number, sig: NodeJS.Signals): boolean {
  if (platform() === 'win32' && pid > 0) {
    try {
      execFileSync('taskkill', ['/T', '/F', '/PID', String(pid)], {
        stdio: 'ignore',
        timeout: 5000,
      });
      return true;
    } catch {
      // Fall through to process.kill if taskkill failed or process already exited.
    }
  }
  if (platform() !== 'win32' && pid > 1) {
    try {
      process.kill(-pid, sig);
    } catch {}
  }
  try {
    process.kill(pid, sig);
    return true;
  } catch {
    return false;
  }
}

/** Disposes the private groups' browser contexts on this port; returns how many. */
async function disposeGroupContexts(): Promise<number> {
  if (DRY_RUN) return 0;
  // The meta file names context ids, not the browser that made them: dispose only on a browser
  // this workspace may act on (this package launched it, or open recorded consent for it).
  if (await attachRefusal(PORT, WORKSPACE)) return 0;
  try {
    return await disposeAllGroupContexts(PORT, WORKSPACE);
  } catch {
    return 0;
  }
}

/** Stops the pipe host of this port when its command line is the host script; removes its record. */
async function stopPipeHost(stateDir: string) {
  const file = pipeHostFileIn(stateDir, PORT);
  const info = readPipeHost(PORT, dirname(dirname(dirname(dirname(stateDir)))));
  if (info && platform() !== 'win32') {
    let command = '';
    try {
      command = execFileSync(
        'ps',
        ['-p', String(info.hostPid), '-o', 'command='],
        {
          encoding: 'utf8',
          stdio: ['ignore', 'pipe', 'ignore'],
        }
      );
    } catch {}
    if (command.includes('chrome-pipe-host')) {
      for (const sig of ['SIGTERM', 'SIGKILL'] as const) {
        try {
          process.kill(info.hostPid, sig);
        } catch {
          break;
        }
        if (await waitForExit(info.hostPid, 1500)) break;
      }
    }
  }
  rmSync(file, { force: true });
}

async function cleanupSession() {
  // A proxy forwards to this browser; it must not outlive it. A dry run changes nothing.
  if (!DRY_RUN) await stopProxyFor(PORT, CHROME_STATE_DIR);
  const stoppedBridge =
    !DRY_RUN && (await stopDefaultBrowserBridge(PORT, CHROME_STATE_DIR));
  const disposedContexts = await disposeGroupContexts();
  let session = readSession(SESSION_FILE);
  if (
    DRY_RUN &&
    !session &&
    hasLiveDefaultBrowserBridge(PORT, CHROME_STATE_DIR)
  ) {
    ok({
      status: 'CLEANUP_DRY_RUN',
      port: PORT_NUMBER,
      defaultBrowserBridge: true,
      wouldStopBridge: true,
      wouldKill: false,
      userBrowserPreserved: true,
      workspace: WORKSPACE,
    });
    return;
  }
  if (stoppedBridge && !session) {
    clearMatchingActiveSession(CHROME_STATE_DIR, PORT);
    clearSessionTmpState(CHROME_STATE_DIR, PORT);
    removeSessionMeta(PORT, WORKSPACE);
    ok({
      status: 'CLEANED_UP',
      port: PORT_NUMBER,
      defaultBrowserBridgeStopped: true,
      userBrowserPreserved: true,
      disposedContexts,
      workspace: WORKSPACE,
    });
    return;
  }
  let sessionFile = SESSION_FILE;
  let owner: Record<string, unknown> = { workspace: WORKSPACE, sessionFile };
  if (!session) {
    const found = await discoverListenerSession(null, PORT);
    if (found.session === undefined) {
      console.error(
        `[BROWSER] No tracked session found for port ${PORT} (${found.reason})`
      );
      if (disposedContexts)
        updateSessionMeta(
          PORT,
          { contexts: undefined, groups: undefined },
          WORKSPACE
        );
      ok({
        status: 'NO_TRACKED_SESSION',
        port: PORT_NUMBER,
        disposedContexts,
        reason: found.reason,
        listenerPid: found.listenerPid,
        workspace: found.workspace,
      });
      return;
    }
    session = found.session;
    sessionFile = found.sessionFile;
    owner = {
      workspace: found.workspace,
      sessionFile,
      discoveredFromListener: true,
    };
    console.error(
      `[BROWSER] Port ${PORT} belongs to the session of workspace ${found.workspace}`
    );
  }
  if (String(session.port) !== String(PORT)) {
    err(
      `Tracked session port mismatch: expected ${PORT}, found ${session.port}`
    );
  }
  if (!processMatchesTrackedSession(session)) {
    console.error(
      `[BROWSER] Refusing to kill pid=${session.pid}; it does not match the tracked CDP port/profile`
    );
    if (DRY_RUN) {
      ok({
        status: 'CLEANUP_DRY_RUN',
        port: PORT_NUMBER,
        pid: session.pid,
        matchesTrackedSession: false,
        wouldKill: false,
        ...owner,
      });
      return;
    }
    try {
      rmSync(sessionFile, { force: true });
    } catch {}
    await stopPipeHost(dirname(sessionFile));
    removeMachineSession(PORT);
    clearMatchingActiveSession(CHROME_STATE_DIR, PORT);
    clearSessionTmpState(CHROME_STATE_DIR, PORT);
    removeSessionMeta(PORT, WORKSPACE);
    ok({
      status: 'STALE_SESSION_REMOVED',
      port: PORT_NUMBER,
      disposedContexts,
      ...owner,
    });
    return;
  }

  if (DRY_RUN) {
    ok({
      status: 'CLEANUP_DRY_RUN',
      port: PORT_NUMBER,
      pid: session.pid,
      matchesTrackedSession: true,
      wouldKill: true,
      profileDir: session.profileDir,
      ...owner,
    });
    return;
  }

  const closeWs =
    session.wsUrl || (await checkRunning(PORT))?.webSocketDebuggerUrl;
  if (closeWs) {
    try {
      const conn = await connectCDP(closeWs, { timeoutMs: 800 });
      try {
        await conn.send('Browser.close');
      } finally {
        conn.close();
      }
    } catch {}
  }

  if (killChromeTree(session.pid, 'SIGTERM')) {
    console.error(`[BROWSER] Sent SIGTERM to Chrome pid=${session.pid}`);
  } else {
    console.error(`[BROWSER] Process pid=${session.pid} already gone`);
  }
  const exited = await waitForExit(session.pid);
  if (!exited) {
    if (killChromeTree(session.pid, 'SIGKILL')) {
      console.error(`[BROWSER] Sent SIGKILL to Chrome pid=${session.pid}`);
    }
    await waitForExit(session.pid, 1000);
  }
  await stopPipeHost(dirname(sessionFile));

  if (session.profileDir && existsSync(session.profileDir)) {
    try {
      await removeDirWithRetry(session.profileDir);
      console.error(`[BROWSER] Removed profile: ${session.profileDir}`);
    } catch (e) {
      console.error(`[BROWSER] Could not remove profile: ${errorMessage(e)}`);
    }
  }

  try {
    rmSync(sessionFile, { force: true });
  } catch {}
  removeMachineSession(PORT);
  clearMatchingActiveSession(CHROME_STATE_DIR, PORT);
  clearSessionTmpState(CHROME_STATE_DIR, PORT);
  removeSessionMeta(PORT, WORKSPACE);
  removeStoredLocalStorage(PORT, WORKSPACE);
  if (
    typeof owner.workspace === 'string' &&
    owner.workspace !== WORKSPACE &&
    existsSync(owner.workspace)
  ) {
    clearMatchingActiveSession(stateDirFor(owner.workspace), PORT);
    clearSessionTmpState(stateDirFor(owner.workspace), PORT);
    removeSessionMeta(PORT, owner.workspace);
  }
  console.error('[BROWSER] Session cleaned up');
  ok({
    status: 'CLEANED_UP',
    port: PORT_NUMBER,
    pid: session.pid,
    disposedContexts,
    ...owner,
  });
}

if (CLEANUP) {
  await cleanupSession();
  process.exit(0);
}

if (REAL_PROFILE && HEADLESS)
  err(
    '--profile drives the real profile in a visible window; drop --headless, or drop --profile for an isolated headless session.'
  );

const proxy = effectiveProxy(
  {
    server: PROXY_SERVER,
    bypassList: PROXY_BYPASS_LIST,
    pacUrl: PROXY_PAC_URL,
  },
  loadProxyConfig(CONFIG_PATH, {
    fail: err,
    warn: line => console.error(line),
  })
);
const proxyRequested = Boolean(proxy.server || proxy.pacUrl);
// Refused here too, so a denylisted flag fails even when the port already has a browser.
try {
  validateChromeFlags(CHROME_FLAGS);
} catch (e) {
  err(errorMessage(e));
}
if (hasFlag('--chrome-flags') && !CHROME_FLAGS.length)
  err('--chrome-flags needs a comma-separated list of --name or --name=value');
const typedLaunchFlags = [
  CHROME_FLAGS.length && '--chrome-flags',
  DISABLE_FEATURES && '--disableFeatures',
  BLINK_FEATURES && '--blinkFeatures',
].filter(Boolean);

let allowOrigins: string[] | undefined;
try {
  allowOrigins = ALLOW_ORIGIN_ARG
    ? [...new Set(ALLOW_ORIGIN_ARG.split(',').map(normalizeOrigin))]
    : undefined;
} catch (e) {
  err(errorMessage(e));
}
if (hasFlag('--allow-origin') && !allowOrigins)
  err('--allow-origin needs a comma-separated list of origins');
if (HAS_GROUP && NO_GROUP) err('Use one of --group and --no-group');
if (GROUP_NAME && !GROUP_NAME_PATTERN.test(GROUP_NAME))
  err(
    'group name: 1-64 chars (letters, digits, emoji, . _ -, or single internal spaces)'
  );

type OpenCookiesSpec = {
  domains?: string[];
  from?:
    | 'default'
    | {
        default?: boolean;
        port?: number;
        profile?: string;
        sourcePort?: number;
        chromePath?: string;
        storageState?: string;
      };
  urls?: string[];
  exportStorageState?: string;
  dryRun?: boolean;
};

let openCookies: OpenCookiesSpec | undefined;
if (HAS_COOKIES) {
  if (!ACKNOWLEDGE)
    err(
      "--cookies needs --acknowledge (acknowledge: true): importing cookies reads session secrets; only with the user's explicit consent"
    );
  if (ATTACH)
    err(
      '--attach cannot combine with --cookies; an attached browser already holds its cookies'
    );
  try {
    const parsed: unknown = JSON.parse(COOKIES_RAW);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
      throw new Error('--cookies expects a JSON object');
    openCookies = parsed;
  } catch (e) {
    err(`Invalid --cookies JSON: ${errorMessage(e)}`);
  }
  const fromObj =
    openCookies.from && typeof openCookies.from === 'object'
      ? openCookies.from
      : undefined;
  const needsDomains = !fromObj?.storageState;
  if (
    needsDomains &&
    (!Array.isArray(openCookies.domains) || openCookies.domains.length === 0)
  )
    err('--cookies needs non-empty domains (for example ["example.com"])');
}

function runCookieImport(): {
  imported: boolean;
  domains?: string[];
  cookieNames?: string[];
  exportStorageState?: string;
  dryRun?: boolean;
} {
  if (!openCookies) return { imported: true };
  const from = openCookies.from;
  const exportOnlySamePort = Boolean(
    openCookies.exportStorageState &&
    from &&
    typeof from === 'object' &&
    from.port !== undefined &&
    String(from.port) === PORT
  );
  const bridgeArgs = [
    join(ENGINE_DIR, 'cookie-bridge.mjs'),
    '--i-understand-secrets',
    ...(exportOnlySamePort ? [] : ['--to-port', PORT]),
  ];
  if (!from || from === 'default' || from.default === true) {
    bridgeArgs.push('--from-default');
  } else if (from.port !== undefined) {
    bridgeArgs.push('--from-port', String(from.port));
  } else if (from.storageState !== undefined) {
    bridgeArgs.push('--from-storage-state', String(from.storageState));
  } else if (from.profile !== undefined) {
    bridgeArgs.push('--from-profile', String(from.profile));
    if (from.sourcePort !== undefined)
      bridgeArgs.push('--source-port', String(from.sourcePort));
    if (from.chromePath !== undefined)
      bridgeArgs.push('--chromePath', String(from.chromePath));
  } else {
    bridgeArgs.push('--from-default');
  }
  if (openCookies.domains?.length)
    bridgeArgs.push('--confirm-domains', openCookies.domains.join(','));
  if (openCookies.urls?.length)
    bridgeArgs.push('--urls', openCookies.urls.join(','));
  if (openCookies.exportStorageState)
    bridgeArgs.push('--export-storage-state', openCookies.exportStorageState);
  if (openCookies.dryRun) bridgeArgs.push('--dry-run');

  const res = spawnSync(process.execPath, bridgeArgs, {
    cwd: WORKSPACE,
    encoding: 'utf8',
    timeout: 30000,
  });
  if (res.status !== 0) {
    const detail =
      `${res.stderr ?? ''}\n${res.stdout ?? ''}`
        .split('\n')
        .map(line => line.trim())
        .find(line => /^\[(COOKIE_BRIDGE|EXCEPTION|FINDING)\]/.test(line)) ||
      `cookie import exited with ${res.status ?? 'unknown'}`;
    throw new Error(detail);
  }
  const namesMatch = /^\[FINDING\] cookie-names=(.*)$/m.exec(res.stdout ?? '');
  const cookieNames = namesMatch?.[1]
    ? namesMatch[1].split(',').filter(Boolean)
    : [];
  return {
    imported: !exportOnlySamePort && !openCookies.dryRun,
    ...(openCookies.domains?.length ? { domains: openCookies.domains } : {}),
    ...(cookieNames.length ? { cookieNames } : {}),
    ...(openCookies.exportStorageState
      ? { exportStorageState: openCookies.exportStorageState }
      : {}),
    ...(openCookies.dryRun ? { dryRun: true } : {}),
  };
}

if (REMOTE) {
  if (!ACKNOWLEDGE)
    err(
      "--remote needs --acknowledge (acknowledge: true): a remote browser is a third party that receives the pages, cookies and typed input of this session; only with the user's explicit consent"
    );
  try {
    parseRemoteUrl(REMOTE_URL);
  } catch (e) {
    err(errorMessage(e));
  }
  const disallowed = [
    (EXPLICIT_HEADLESS || EXPLICIT_VISIBLE) && '--headless',
    ATTACH && '--attach',
    DEFAULT_BROWSER && '--default-browser',
    HAS_COOKIES && '--cookies',
    NO_SANDBOX && '--no-sandbox',
    (HAS_GROUP || NO_GROUP) && '--group',
    REAL_PROFILE && '--profile',
    CHROME_PATH && '--chromePath',
    proxyRequested && 'proxy settings',
    ENABLE_FEATURES && '--enableFeatures',
    USER_AGENT && '--userAgent',
    hasFlag('--windowSize') && '--windowSize',
    ...typedLaunchFlags,
  ].filter(Boolean);
  if (disallowed.length)
    err(
      `--remote never launches a browser, so ${disallowed.join(', ')} cannot apply`
    );
}
if (DEFAULT_BROWSER) {
  if (!ACKNOWLEDGE)
    err(
      "--default-browser needs --acknowledge (acknowledge: true): connecting to your default browser exposes logged-in pages and cookies; only with the user's explicit consent"
    );
  const disallowed = [
    HEADLESS && '--headless',
    ATTACH && '--attach',
    HAS_COOKIES && '--cookies',
    NO_SANDBOX && '--no-sandbox',
  ].filter(Boolean);
  if (disallowed.length)
    err(`--default-browser cannot combine with ${disallowed.join(', ')}`);
}
if (ATTACH) {
  if (!hasFlag('--port')) err('--attach needs --port');
  if (!ACKNOWLEDGE)
    err(
      "--attach needs --acknowledge (acknowledge: true): attaching exposes the browser's logged-in pages and cookies; only with the user's explicit consent"
    );
  const launching = [
    (EXPLICIT_HEADLESS || EXPLICIT_VISIBLE) && '--headless',
    REAL_PROFILE && '--profile',
    CHROME_PATH && '--chromePath',
    NO_SANDBOX && '--no-sandbox',
    proxyRequested && 'proxy settings',
    ENABLE_FEATURES && '--enableFeatures',
    USER_AGENT && '--userAgent',
    hasFlag('--windowSize') && '--windowSize',
    ...typedLaunchFlags,
  ].filter(Boolean);
  if (launching.length)
    err(
      `--attach never launches a browser, so ${launching.join(', ')} cannot apply`
    );
}

let emulation: Emulation | undefined;
if (hasFlag('--emulation')) {
  try {
    emulation = parseEmulation(getArg('--emulation', ''), {
      acknowledged: ACKNOWLEDGE,
    });
  } catch (e) {
    console.log(JSON.stringify({ status: 'ERROR', message: errorMessage(e) }));
    process.exit(2);
  }
}
/** What the session meta holds after this call: the new object, nothing for a reset, no change when absent. */
const emulationPatch =
  emulation === undefined
    ? {}
    : { emulation: emulation.reset === true ? undefined : emulation };
const emulationReport = emulation
  ? { emulation: emulationReply(emulation) }
  : {};

async function probeOpenedTabWebMcp(targetId?: string) {
  if (!URL_ARG || /^(about:blank|data:)/i.test(URL_ARG)) return {};
  try {
    const pages = (
      await chromeEndpoint(PORT)
        .targets()
        .catch(() => [])
    ).filter(t => t.type === 'page' && t.webSocketDebuggerUrl);
    const chosen =
      (targetId ? pages.find(t => t.id === targetId) : undefined) ?? pages[0];
    if (!chosen?.webSocketDebuggerUrl) return {};
    const conn = await connectCDP(chosen.webSocketDebuggerUrl, {
      timeoutMs: 2000,
    });
    try {
      const probed = await probeWebMcpOnce(conn, 50);
      return probed.summaries.length ? { webmcpTools: probed.summaries } : {};
    } finally {
      conn.close();
    }
  } catch {
    return {};
  }
}

async function openTab(
  url: string,
  allowed?: readonly string[]
): Promise<string> {
  try {
    return await openSelectedTab(
      PORT,
      url,
      line => console.error(line),
      allowed
    );
  } catch (e) {
    return err(
      `Chrome on port ${PORT} is reused, but opening ${url} failed: ${errorMessage(e)}`
    );
  }
}

const existing = await checkRunning(PORT);
if (ATTACH && !existing)
  err(
    `Nothing is listening on port ${PORT}: --attach connects only to a Chrome already running on that exact port. Nothing was launched and no other port was scanned. Start Chrome with --remote-debugging-port=${PORT}, or call open without attach to launch an isolated browser.`
  );
// The list a navigation of this call is checked against: a reused browser keeps its own list
// unless this call sets one; a fresh launch starts from this call's list only.
const effectiveOrigins = existing
  ? (allowOrigins ?? readSessionMeta(PORT, WORKSPACE).allowOrigins)
  : allowOrigins;
if (URL_ARG) {
  const scheme = urlSchemeRefusal(URL_ARG, '--url', null);
  if (scheme) err(scheme);
  const violation = originViolation(URL_ARG, effectiveOrigins);
  if (violation) err(`${URL_ARG}: ${violation}`);
  // A page loaded from another browser's DevTools endpoint can drive that browser.
  const reach = await devtoolsReachRefusal(URL_ARG, PORT, WORKSPACE);
  if (reach) err(reach);
}

/**
 * Chrome navigates the launch URL itself, so a redirect can leave the allowlist after the
 * pre-launch check. Wait for the first page to settle, then close it and fail if it left.
 */
async function enforceLaunchUrlOrigin() {
  let last = '';
  for (let tries = 0; tries < 20; tries++) {
    await new Promise(r => setTimeout(r, 250));
    const pages = (
      await fetch(`http://127.0.0.1:${PORT}/json/list`)
        .then(
          r => r.json() as Promise<{ id: string; type: string; url: string }[]>
        )
        .catch(() => [])
    ).filter(t => t.type === 'page');
    const page = pages[0];
    if (!page) continue;
    const settled =
      page.url === last && !/^(about:blank|chrome:)/.test(page.url);
    last = page.url;
    if (!settled) continue;
    const violation = originViolation(page.url, allowOrigins);
    if (violation) {
      await fetch(`http://127.0.0.1:${PORT}/json/close/${page.id}`).catch(
        () => undefined
      );
      err(
        `The launch URL redirected to ${page.url}, outside the allowlist; the tab was closed. ${violation}`
      );
    }
    return;
  }
}

/** What an attached endpoint is, from what Chrome and this workspace's session file say; never a guess. */
function profileKind(browser: string, isolatedSession: boolean) {
  if (isolatedSession) return 'isolated (launched by octocode open)';
  if (browser.startsWith('HeadlessChrome')) return 'headless isolated';
  return 'unknown (a real profile cannot be told from a separate one over CDP)';
}

async function attachedFacts(
  info: { Browser: string },
  isolatedSession: boolean
) {
  const rows = await chromeEndpoint(PORT)
    .targets()
    .catch(() => []);
  const pages = rows.filter(row => row.type === 'page');
  return {
    attached: true,
    browserVersion: info.Browser,
    profile: profileKind(info.Browser, isolatedSession),
    openTabCount: pages.length,
    openTabs: pages.map(row => originAndPath(row.url)),
  };
}

if (REMOTE) {
  const ownBridgeExists = existsSync(bridgeStateFile(CHROME_STATE_DIR, PORT));
  if (existing && !ownBridgeExists) {
    err(
      `Port ${PORT} is already in use by another browser session; pass a free --port (for example --port 9223) or run cleanup --port ${PORT} first.`
    );
  }
  mkdirSync(CHROME_STATE_DIR, { recursive: true, mode: 0o700 });
  let bridge: Awaited<ReturnType<typeof ensureDefaultBrowserBridge>>;
  try {
    bridge = await ensureDefaultBrowserBridge({
      listenPort: PORT,
      upstreamWsUrl: '',
      family: 'remote',
      stateDir: CHROME_STATE_DIR,
      remoteUrl: REMOTE_URL,
    });
  } catch (e) {
    err(errorMessage(e));
  }
  if (allowOrigins || emulation)
    updateSessionMeta(
      PORT,
      { ...(allowOrigins ? { allowOrigins } : {}), ...emulationPatch },
      WORKSPACE
    );
  const targetId = URL_ARG
    ? await openTab(URL_ARG, effectiveOrigins)
    : undefined;
  const sessionTmp = ensureSessionTmpDir(WORKSPACE, PORT, {
    fresh: !bridge.reused,
  });
  recordActiveSession(CHROME_STATE_DIR, {
    port: PORT,
    wsUrl: bridge.wsUrl,
    reused: bridge.reused,
    ...(targetId ? { targetId } : {}),
  });
  ok({
    status: 'BROWSER_READY',
    remote: redactRemoteUrl(REMOTE_URL),
    wsUrl: bridge.wsUrl,
    port: PORT_NUMBER,
    reused: bridge.reused,
    browser: bridge.browser,
    isolated: false,
    bridgeMode: 'remote',
    sessionTmpDir: sessionTmp.relDir,
    profileNote: `Connected to a remote browser through a local CDP bridge on port ${PORT}; its provider receives this session's pages, cookies and input. cleanup stops only the bridge and leaves the remote browser running.`,
    ...emulationReport,
    ...(targetId ? { url: URL_ARG || 'about:blank', targetId } : {}),
    ...(effectiveOrigins ? { allowOrigins: effectiveOrigins } : {}),
  });
  process.exit(0);
}
if (DEFAULT_BROWSER) {
  if (HEADLESS) {
    err(
      '--default-browser cannot combine with --headless; defaultBrowser is always visible (non-headless).'
    );
  }
  if (NO_GROUP || GROUP_NAME !== DEFAULT_OCTOCODE_GROUP) {
    err(
      `--default-browser always uses the '${DEFAULT_OCTOCODE_GROUP}' group so agent tabs never mix with your personal tabs.`
    );
  }
  const found = discoverDefaultBrowser();
  if (found.kind === 'permission-denied') {
    err(
      `macOS blocked reading ${found.userDataDir} (EPERM/EACCES). Grant your terminal or IDE access under System Settings > Privacy & Security > Files & Folders, then retry.`
    );
  }
  if (
    (found.kind === 'running-locked' || found.kind === 'unlocked-profile') &&
    platform() === 'darwin' &&
    (found.kind === 'running-locked' || found.family === 'chrome')
  ) {
    // Automated macOS personal Chrome bridge: launches/activates Chrome if needed and bridges
    // tabs, Octocode🐙 window/tab groups, and navigation automatically (upgrading seamlessly if
    // the Octocode🐙 Chrome Bridge extension or DevToolsActivePort connects).
    activateDefaultBrowserApp(found.family);
    const ownBridgeExists = existsSync(bridgeStateFile(CHROME_STATE_DIR, PORT));
    if (existing && !ownBridgeExists) {
      err(
        `Port ${PORT} is already in use by another browser session; pass a free --port (for example --port 9223) or run cleanup --port ${PORT} first.`
      );
    }
    let bridge: Awaited<ReturnType<typeof ensureDefaultBrowserBridge>>;
    try {
      bridge = await ensureDefaultBrowserBridge({
        listenPort: PORT,
        upstreamWsUrl: `macos-jxa://${found.family}`,
        family: found.family,
        stateDir: CHROME_STATE_DIR,
      });
    } catch (e) {
      err(errorMessage(e));
    }
    updateSessionMeta(
      PORT,
      {
        defaultBrowser: true,
        ...(allowOrigins ? { allowOrigins } : {}),
        ...emulationPatch,
      },
      WORKSPACE
    );
    let targetId = URL_ARG
      ? await openTab(URL_ARG, effectiveOrigins)
      : undefined;
    let groupReport: Record<string, unknown> = {};
    if (GROUP_NAME) {
      if (!targetId) {
        const liveIds = new Set(
          (
            await chromeEndpoint(PORT)
              .targets()
              .catch(() => [])
          ).map(t => t.id)
        );
        const existingGroupTab = (
          readSessionMeta(PORT, WORKSPACE).groups?.[GROUP_NAME] ?? []
        ).find(id => liveIds.has(id));
        targetId =
          existingGroupTab ?? (await openTab('about:blank', effectiveOrigins));
      }
      try {
        const grouped = await registerTabsInGroup(
          PORT,
          GROUP_NAME,
          [targetId],
          WORKSPACE
        );
        groupReport = {
          group: grouped.group,
          ...(grouped.visualTabGroup
            ? { visualTabGroup: grouped.visualTabGroup }
            : {}),
        };
      } catch (e) {
        err(errorMessage(e));
      }
    }
    const sessionTmp = ensureSessionTmpDir(WORKSPACE, PORT, {
      fresh: !bridge.reused,
    });
    recordActiveSession(CHROME_STATE_DIR, {
      port: PORT,
      wsUrl: bridge.wsUrl,
      reused: bridge.reused,
      ...(targetId ? { targetId } : {}),
    });
    ok({
      status: 'BROWSER_READY',
      defaultBrowser: true,
      family: found.family,
      wsUrl: bridge.wsUrl,
      port: PORT_NUMBER,
      reused: bridge.reused,
      browser: bridge.browser,
      isolated: false,
      bridgeMode: 'macos-automation',
      sessionTmpDir: sessionTmp.relDir,
      fullCdpTip:
        'Enable chrome://inspect/#remote-debugging once in Chrome 144+ for full 59-domain CDP and automatic in-page purple-gradient UX with zero extensions or AppleScript toggles.',
      profileNote: `Connected automatically to your default ${found.family} (non-headless) on port ${PORT}; cleanup stops only the local bridge and leaves your browser open.`,
      ...emulationReport,
      ...groupReport,
      ...(targetId ? { url: URL_ARG || 'about:blank', targetId } : {}),
      ...(effectiveOrigins ? { allowOrigins: effectiveOrigins } : {}),
    });
    process.exit(0);
  }
  if (found.kind === 'active-port') {
    activateDefaultBrowserApp(found.family);
    console.error(
      `[BROWSER] Connecting to default ${found.family} (${found.upstreamWsUrl}); click "Allow" in Chrome if prompted...`
    );
    const ownBridgeExists = existsSync(bridgeStateFile(CHROME_STATE_DIR, PORT));
    if (existing && !ownBridgeExists) {
      err(
        `Port ${PORT} is already in use by another browser session; pass a free --port (for example --port 9223) or run cleanup --port ${PORT} first.`
      );
    }
    let bridge: Awaited<ReturnType<typeof ensureDefaultBrowserBridge>>;
    try {
      bridge = await ensureDefaultBrowserBridge({
        listenPort: PORT,
        upstreamWsUrl: found.upstreamWsUrl,
        family: found.family,
        stateDir: CHROME_STATE_DIR,
      });
    } catch (e) {
      err(errorMessage(e));
    }
    updateSessionMeta(
      PORT,
      {
        defaultBrowser: true,
        ...(allowOrigins ? { allowOrigins } : {}),
        ...emulationPatch,
      },
      WORKSPACE
    );
    let targetId = URL_ARG
      ? await openTab(URL_ARG, effectiveOrigins)
      : undefined;
    let groupReport: Record<string, unknown> = {};
    if (GROUP_NAME) {
      if (!targetId) {
        const liveIds = new Set(
          (
            await chromeEndpoint(PORT)
              .targets()
              .catch(() => [])
          ).map(t => t.id)
        );
        const existingGroupTab = (
          readSessionMeta(PORT, WORKSPACE).groups?.[GROUP_NAME] ?? []
        ).find(id => liveIds.has(id));
        targetId =
          existingGroupTab ?? (await openTab('about:blank', effectiveOrigins));
      }
      try {
        const grouped = await registerTabsInGroup(
          PORT,
          GROUP_NAME,
          [targetId],
          WORKSPACE
        );
        groupReport = {
          group: grouped.group,
          ...(grouped.visualTabGroup
            ? { visualTabGroup: grouped.visualTabGroup }
            : {}),
        };
      } catch (e) {
        err(errorMessage(e));
      }
    }
    const sessionTmp = ensureSessionTmpDir(WORKSPACE, PORT, {
      fresh: !bridge.reused,
    });
    recordActiveSession(CHROME_STATE_DIR, {
      port: PORT,
      wsUrl: bridge.wsUrl,
      reused: bridge.reused,
      ...(targetId ? { targetId } : {}),
    });
    ok({
      status: 'BROWSER_READY',
      defaultBrowser: true,
      family: found.family,
      wsUrl: bridge.wsUrl,
      port: PORT_NUMBER,
      reused: bridge.reused,
      browser: bridge.browser,
      isolated: false,
      bridgeMode: 'devtools-active-port',
      sessionTmpDir: sessionTmp.relDir,
      profileNote: `Connected to your default ${found.family} via local CDP bridge on port ${PORT}; cleanup stops only the bridge and leaves your browser open.`,
      ...emulationReport,
      ...groupReport,
      ...(targetId ? { url: URL_ARG || 'about:blank', targetId } : {}),
      ...(effectiveOrigins ? { allowOrigins: effectiveOrigins } : {}),
    });
    process.exit(0);
  }
  if (found.kind === 'running-locked') {
    err(
      `Default ${found.family} is running with remote debugging off. Enable chrome://inspect/#remote-debugging ("Allow remote debugging for this browser instance"), then retry open with defaultBrowser: true, acknowledge: true.`
    );
  }
  if (found.kind === 'not-found') {
    err(
      'No default Chrome/Chromium/Brave profile directory found; call open without defaultBrowser to launch an isolated Chrome.'
    );
  }
  // `kind === 'unlocked-profile'`: fall through to real-profile launch when allowed by browser version!
}

if (existing) {
  // Report which workspace's isolated session owns the reused browser, if any.
  const owner = await discoverListenerSession(existing, PORT);
  // A listener this package did not launch holds someone's logged-in pages and cookies: attach only on consent.
  if (!owner.session && !ATTACH)
    err(
      `A browser this package did not launch is listening on port ${PORT}. Attaching exposes its logged-in pages and cookies: ask the user, then retry with attach: true and acknowledge: true.`
    );
  const notApplied = [
    proxyRequested && 'proxy settings',
    ENABLE_FEATURES && '--enableFeatures',
    REAL_PROFILE && '--profile',
    USER_AGENT && '--userAgent',
    hasFlag('--windowSize') && '--windowSize',
    NO_SANDBOX && '--no-sandbox',
    ...typedLaunchFlags,
  ].filter(Boolean);
  if (allowOrigins || emulation)
    updateSessionMeta(
      PORT,
      { ...(allowOrigins ? { allowOrigins } : {}), ...emulationPatch },
      WORKSPACE
    );
  let cookiesReport: {
    cookies?: ReturnType<typeof runCookieImport>;
  } = {};
  if (openCookies) {
    try {
      cookiesReport = { cookies: runCookieImport() };
    } catch (e) {
      err(errorMessage(e));
    }
  }
  // A reused browser keeps its tabs: the requested URL opens in a new tab that later commands
  // without a target use, and the result reports it.
  let targetId = URL_ARG ? await openTab(URL_ARG, effectiveOrigins) : undefined;
  let groupReport: Record<string, unknown> = {};
  const reuseGroupName =
    GROUP_NAME &&
    !(!HAS_GROUP && openCookies && cookiesReport.cookies?.imported === false)
      ? GROUP_NAME
      : '';
  if (reuseGroupName) {
    targetId ??= await openTab('about:blank', effectiveOrigins);
    try {
      const grouped = await registerTabsInGroup(
        PORT,
        reuseGroupName,
        [targetId],
        WORKSPACE
      );
      groupReport = {
        group: grouped.group,
        ...(grouped.visualTabGroup
          ? { visualTabGroup: grouped.visualTabGroup }
          : {}),
      };
    } catch (e) {
      err(errorMessage(e));
    }
  }
  // A browser another workspace owns gets no state here: report the folder this cwd's commands use.
  const foreignOwner = Boolean(
    owner.workspace && owner.workspace !== WORKSPACE
  );
  const sessionTmp = foreignOwner
    ? { relDir: sessionTmpRelDir(WORKSPACE, PORT) }
    : ensureSessionTmpDir(WORKSPACE, PORT, { fresh: false });
  const selectedId = targetId;
  // Commands without a port use this browser next, unless another workspace owns it.
  if (!owner.workspace || owner.workspace === WORKSPACE)
    recordActiveSession(CHROME_STATE_DIR, {
      port: PORT,
      pid: owner.session?.pid,
      wsUrl: existing.webSocketDebuggerUrl,
      reused: true,
      targetId: selectedId,
    });
  // Facts about the attached endpoint are read after the url tab opened: they are part of it.
  const attachedReply = ATTACH
    ? await attachedFacts(existing, Boolean(owner.session))
    : {};
  ok({
    status: 'BROWSER_READY',
    wsUrl: existing.webSocketDebuggerUrl,
    port: PORT_NUMBER,
    reused: true,
    sessionTmpDir: sessionTmp.relDir,
    ...attachedReply,
    ...emulationReport,
    ...cookiesReport,
    ...groupReport,
    ...(targetId ? { url: URL_ARG || 'about:blank', targetId } : {}),
    ...(await probeOpenedTabWebMcp(targetId)),
    browser: existing.Browser,
    ...(effectiveOrigins ? { allowOrigins: effectiveOrigins } : {}),
    ...(owner.session
      ? {
          isolated: true,
          sessionFile: owner.sessionFile,
          workspace: owner.workspace,
        }
      : {}),
    proxyConfigured: false,
    proxyRequested,
    enableFeaturesRequested: ENABLE_FEATURES || undefined,
    ...(notApplied.length ? { launchFlagsIgnored: true } : {}),
    warning: notApplied.length
      ? `Existing Chrome was reused; ${notApplied.join(', ')} apply only when launching a fresh browser and were not applied. Run cleanup or use another port for a fresh session.`
      : undefined,
  });
  process.exit(0);
}

const chromePath = CHROME_PATH || findChrome();
if (!chromePath)
  err(
    'Chrome not found. Install Google Chrome from https://www.google.com/chrome/ or pass --chromePath <path>'
  );
if (CHROME_PATH && !existsSync(CHROME_PATH))
  err(`Chrome not found at --chromePath: ${CHROME_PATH}`);

let userDataDir;
let usingIsolatedProfile = false;

mkdirSync(CHROME_STATE_DIR, { recursive: true, mode: 0o700 });

if (REAL_PROFILE || DEFAULT_BROWSER) {
  const plan = planRealProfile({
    chromePath,
    profile: PROFILE,
    os: platform(),
    env: process.env,
    major: () => browserMajorVersion(chromePath, platform()),
  });
  if ('error' in plan) err(plan.error);
  userDataDir = plan.userDataDir;
  console.error(
    '[BROWSER] WARNING: Using real user Chrome profile. CDP scripts will have access'
  );
  console.error(
    '[BROWSER] WARNING: to all cookies, auth tokens, and sessions in this profile.'
  );
  console.error(
    '[BROWSER] WARNING: Use --headless for isolated inspection without profile access.'
  );
} else {
  usingIsolatedProfile = true;
  mkdirSync(HEADLESS_PROFILE_DIR, { recursive: true, mode: 0o700 });
  userDataDir = HEADLESS_PROFILE_DIR;
  if (!HEADLESS)
    console.error(
      '[BROWSER] Visible isolated profile (pass --profile <name> for the real profile, after approval)'
    );
}

let chromeArgs: string[];
try {
  chromeArgs = chromeLaunchArgs({
    port: PORT,
    userDataDir,
    isolated: usingIsolatedProfile,
    profile: PROFILE,
    headless: HEADLESS,
    os: platform(),
    userAgent: USER_AGENT,
    windowSize: WINDOW_SIZE,
    enableFeatures: ENABLE_FEATURES,
    disableFeatures: DISABLE_FEATURES,
    blinkFeatures: BLINK_FEATURES,
    chromeFlags: CHROME_FLAGS,
    proxy,
    url: openCookies && URL_ARG ? 'about:blank' : URL_ARG,
    noSandbox: NO_SANDBOX,
  });
} catch (e) {
  if (usingIsolatedProfile)
    rmSync(HEADLESS_PROFILE_DIR, { recursive: true, force: true });
  err(errorMessage(e));
}

const launchedFlags = appliedLaunchFlags({
  chromeFlags: CHROME_FLAGS,
  enableFeatures: ENABLE_FEATURES,
  disableFeatures: DISABLE_FEATURES,
  blinkFeatures: BLINK_FEATURES,
  userAgent: USER_AGENT,
  windowSize: hasFlag('--windowSize') ? WINDOW_SIZE : '',
  proxyRequested,
});

const profileLabel = HEADLESS
  ? 'headless'
  : usingIsolatedProfile
    ? 'isolated-cdp'
    : PROFILE;
console.error(
  `[BROWSER] Launching Chrome: headless=${HEADLESS} port=${PORT} profile=${profileLabel}`
);

const sessionTmp = ensureSessionTmpDir(WORKSPACE, PORT, { fresh: true });
// Chrome's start-up complaints (a missing sandbox) go to a file this process can read back.
const launchLog = join(CHROME_STATE_DIR, `cdp-chrome-launch-${PORT}.log`);
const launchLogFd = openSync(launchLog, 'w', 0o600);
// An isolated Chrome is owned by a detached pipe host: Chrome also gets --remote-debugging-pipe, whose root
// session serves PWA.* and the host keeps routes, logpoints and screencasts alive between calls.
const pipeStateFile = pipeHostFileIn(CHROME_STATE_DIR, PORT);
const usePipeHost = usingIsolatedProfile && platform() !== 'win32';
async function launchViaPipeHost(): Promise<{ pid?: number }> {
  rmSync(pipeStateFile, { force: true });
  const configFile = join(CHROME_STATE_DIR, `cdp-pipe-launch-${PORT}.json`);
  writeFileSync(
    configFile,
    JSON.stringify({
      chromeBin: chromePath,
      chromeArgs: [...chromeArgs, '--remote-debugging-pipe'],
      chromeLogPath: launchLog,
      stateFile: pipeStateFile,
      port: PORT,
      token: randomBytes(24).toString('hex'),
      workspace: WORKSPACE,
    }),
    { mode: 0o600 }
  );
  const host = spawn(
    process.execPath,
    [
      fileURLToPath(new URL('./chrome-pipe-host.mjs', import.meta.url)),
      configFile,
    ],
    { detached: true, stdio: 'ignore', cwd: WORKSPACE }
  );
  let hostGone = false;
  host.once('exit', () => {
    hostGone = true;
  });
  host.unref();
  for (let waited = 0; waited < 10000; waited += 50) {
    const info = readPipeHost(PORT, WORKSPACE);
    if (info) return { pid: info.chromePid };
    if (hostGone) break;
    await new Promise(r => setTimeout(r, 50));
  }
  rmSync(configFile, { force: true });
  if (!hostGone && host.pid !== undefined) killChromeTree(host.pid, 'SIGKILL');
  rmSync(HEADLESS_PROFILE_DIR, { recursive: true, force: true });
  clearSessionTmpState(CHROME_STATE_DIR, PORT);
  return err('The Chrome pipe host did not start Chrome');
}
const child: { pid?: number } = usePipeHost
  ? await (async () => {
      closeSync(launchLogFd);
      return launchViaPipeHost();
    })()
  : (() => {
      const direct = spawn(chromePath, chromeArgs, {
        detached: true,
        stdio: ['ignore', 'ignore', launchLogFd],
      });
      closeSync(launchLogFd);
      direct.unref();
      return direct;
    })();
const launchOutput = () => {
  try {
    return readFileSync(launchLog, 'utf8');
  } catch {
    return '';
  }
};
// A fresh browser starts with this call's origin list and no groups from an earlier browser.
removeStoredLocalStorage(PORT, WORKSPACE);
updateSessionMeta(
  PORT,
  {
    allowOrigins,
    groups: undefined,
    contexts: undefined,
    emulation: undefined,
    ...emulationPatch,
  },
  WORKSPACE
);

if (usingIsolatedProfile) writeSession(child.pid);

let attempts = 0;
while (attempts < 40) {
  await new Promise(r => setTimeout(r, 500));
  const info = await checkRunning(PORT);
  if (info) {
    if (usingIsolatedProfile)
      writeSession(child.pid, info.webSocketDebuggerUrl);
    // This call launched the browser, so the cookie bridge's consent check passes for it.
    const launched = browserEndpoint(info.webSocketDebuggerUrl);
    if (openCookies && launched)
      updateSessionMeta(PORT, { browserEndpoint: launched }, WORKSPACE);
    let cookiesReport: {
      cookies?: ReturnType<typeof runCookieImport>;
    } = {};
    if (openCookies) {
      try {
        cookiesReport = { cookies: runCookieImport() };
      } catch (e) {
        if (child.pid !== undefined) {
          killChromeTree(child.pid, 'SIGKILL');
          await waitForExit(child.pid, 2000);
        }
        if (usingIsolatedProfile) {
          rmSync(HEADLESS_PROFILE_DIR, { recursive: true, force: true });
          rmSync(SESSION_FILE, { force: true });
          removeMachineSession(PORT);
        }
        clearSessionTmpState(CHROME_STATE_DIR, PORT);
        rmSync(launchLog, { force: true });
        err(errorMessage(e));
      }
    }
    let initialTargetId: string | undefined;
    if (openCookies && URL_ARG) {
      const pages = (
        await chromeEndpoint(PORT)
          .targets()
          .catch(() => [])
      ).filter(t => t.type === 'page');
      if (pages[0]?.webSocketDebuggerUrl) {
        const navConn = await connectCDP(pages[0].webSocketDebuggerUrl, {
          timeoutMs: 8000,
        });
        try {
          await applyStoredLocalStorage(navConn, PORT, WORKSPACE);
          await navConn.send('Page.enable');
          await navConn.send('Page.navigate', { url: URL_ARG });
          initialTargetId = pages[0].id;
        } finally {
          navConn.close();
        }
      } else {
        initialTargetId = await openTab(URL_ARG, allowOrigins);
      }
    }
    if (URL_ARG && allowOrigins) await enforceLaunchUrlOrigin();
    let groupReport: Record<string, unknown> = {};
    if (GROUP_NAME) {
      if (!initialTargetId) {
        const pages = (
          await chromeEndpoint(PORT)
            .targets()
            .catch(() => [])
        ).filter(t => t.type === 'page');
        initialTargetId =
          pages[0]?.id ?? (await openTab('about:blank', allowOrigins));
      }
      const grouped = await registerTabsInGroup(
        PORT,
        GROUP_NAME,
        [initialTargetId],
        WORKSPACE
      );
      groupReport = {
        group: grouped.group,
        ...(grouped.visualTabGroup
          ? { visualTabGroup: grouped.visualTabGroup }
          : {}),
      };
    }
    recordActiveSession(CHROME_STATE_DIR, {
      port: PORT,
      pid: child.pid,
      wsUrl: info.webSocketDebuggerUrl,
      reused: false,
      ...(initialTargetId ? { targetId: initialTargetId } : {}),
    });
    ok({
      status: 'BROWSER_READY',
      wsUrl: info.webSocketDebuggerUrl,
      port: PORT_NUMBER,
      reused: false,
      browser: info.Browser,
      isolated: usingIsolatedProfile,
      sessionTmpDir: sessionTmp.relDir,
      profileDir: usingIsolatedProfile ? HEADLESS_PROFILE_DIR : undefined,
      profileNote: usingIsolatedProfile
        ? isolatedProfileNote(HEADLESS, PORT)
        : undefined,
      sessionFile: usingIsolatedProfile ? SESSION_FILE : null,
      proxyConfigured: proxyRequested,
      enableFeaturesConfigured: launchFeatures(ENABLE_FEATURES),
      windowSize: WINDOW_SIZE || undefined,
      ...launchedFlags,
      ...(allowOrigins ? { allowOrigins } : {}),
      ...emulationReport,
      ...cookiesReport,
      ...groupReport,
      ...(initialTargetId ? { targetId: initialTargetId } : {}),
      ...(await probeOpenedTabWebMcp(initialTargetId)),
    });
    rmSync(launchLog, { force: true });
    process.exit(0);
  }
  if (isNoSandboxFailure(launchOutput())) break;
  attempts++;
}
const noSandboxFailure = isNoSandboxFailure(launchOutput());
rmSync(launchLog, { force: true });
if (noSandboxFailure) {
  if (child.pid !== undefined) killChromeTree(child.pid, 'SIGKILL');
  if (usingIsolatedProfile) {
    rmSync(HEADLESS_PROFILE_DIR, { recursive: true, force: true });
    rmSync(SESSION_FILE, { force: true });
    removeMachineSession(PORT);
  }
  clearSessionTmpState(CHROME_STATE_DIR, PORT);
  err(`Chrome exited at start: ${NO_SANDBOX_HINT}`);
}

if (usingIsolatedProfile && existsSync(HEADLESS_PROFILE_DIR)) {
  // The isolated child is ours: stop it before deleting the profile it holds.
  if (child.pid !== undefined) {
    killChromeTree(child.pid, 'SIGKILL');
    await waitForExit(child.pid, 2000);
  }
  rmSync(HEADLESS_PROFILE_DIR, { recursive: true, force: true });
  rmSync(SESSION_FILE, { force: true });
  removeMachineSession(PORT);
}
clearSessionTmpState(CHROME_STATE_DIR, PORT);
if (!usingIsolatedProfile) {
  // The real-profile browser we started never exposed CDP; close it gracefully so the
  // profile is not left held by a window the caller cannot drive.
  try {
    if (child.pid !== undefined) process.kill(child.pid, 'SIGTERM');
  } catch {}
  err(
    `Chrome did not expose CDP on port ${PORT} within 20s for the real profile and was asked to quit. This browser build may ignore --remote-debugging-port on its default data directory; use an isolated session with cookies --from-port or --from-storage-state.`
  );
}
err(
  `Chrome did not respond on port ${PORT} after 20s. Try launching manually with --remote-debugging-port=${PORT}`
);
