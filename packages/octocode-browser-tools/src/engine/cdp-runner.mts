#!/usr/bin/env node
import { connectCDP, type Payload } from './cdp-connection.mjs';
import { scriptRefusal } from './cdp-policy.mjs';
import { errorMessage } from './error-message.mjs';
import { applyStoredEmulation } from './emulation-state.mjs';
import {
  installOctocodeTabUx,
  resolveVisualGroupForTab,
} from './octocode-tab-ux.mjs';

import { isAbsolute, join, relative, resolve } from 'path';
import { existsSync } from 'fs';
import { pathToFileURL } from 'url';
import { propagateOctocodeEnv } from './octocode-config.mjs';
import { flagArgs } from './cli-flags.mjs';
import {
  liveSessions,
  noChromeMessage,
  probeFailure,
  selectedTargetId,
  stateDirFor,
} from './session-registry.mjs';
import { octocodeOutputBase } from './engine-io.mjs';
import {
  BROWSER_ENDPOINT_FLAG,
  browserSwapRefusal,
  devtoolsPageRefusal,
  restrictNetworkToLocalhost,
} from './cdp-runner-guard.mjs';
import { SCRIPT_RESULT_FLAG, saveScriptResult } from './script-result.mjs';
import { readPipeHost } from './chrome-host-client.mjs';
import {
  TARGET_SELECTED,
  attachSaveArtifact,
  attachSessionStore,
  createRunDir,
  readJsonObject,
  reportRunError,
  sessionMetaDir as sessionMetaDirFor,
  startRunHistory,
  writeJson,
  writeTargetSnapshot,
} from './cdp-runner-session.mjs';
import {
  attachForeground,
  chromeEndpoint,
  confirmBrowser,
  confirmTabLoaded,
  heldSelection,
  keptTabNote,
  listTargets,
  selectionVia,
  stealthThenNavigate,
} from './cdp-runner-targets.mjs';
import { recipeBound } from './cdp-checks/live-har-wait.mjs';

propagateOctocodeEnv({ cwd: process.cwd(), trusted: true });

const OCTOCODE_OUTPUT_BASE = octocodeOutputBase();
function workspaceOutputPath(candidate: string, label: string) {
  const resolved = resolve(candidate);
  const rel = relative(OCTOCODE_OUTPUT_BASE, resolved);
  if (rel.startsWith('..') || isAbsolute(rel)) {
    console.error(
      `[CDP_RUNNER] ${label} must stay under ${OCTOCODE_OUTPUT_BASE}`
    );
    process.exit(2);
  }
  return resolved;
}
const ENV_SESSION_META_DIR = process.env.CDP_SESSION_META_DIR
  ? workspaceOutputPath(
      process.env.CDP_SESSION_META_DIR,
      'CDP_SESSION_META_DIR'
    )
  : null;
const ENV_OUTPUT_DIR = process.env.CDP_OUTPUT_DIR
  ? workspaceOutputPath(process.env.CDP_OUTPUT_DIR, 'CDP_OUTPUT_DIR')
  : null;
const argv = process.argv.slice(2);
const scriptArg = argv.find(
  a => !a.startsWith('--') && (a.endsWith('.mjs') || a.endsWith('.js'))
);
const { getArg, hasFlag } = flagArgs(argv);
// getArg returns the default whenever the flag has no value, so these are never undefined.

const PORT = getArg('--port', '9222');
const NEW_TAB = getArg('--new-tab', '');
const TARGET_ID = getArg('--target', '');
const TARGET_URL = getArg('--target-url', '');
const TARGET_TYPE = getArg('--target-type', '');
const GROUP = getArg('--group', '');
const GROUP_INDEX = Number(getArg('--group-index', '0'));
const TIMEOUT = Number(getArg('--timeout', '60000'));
const KEEP_TAB = hasFlag('--keep-tab');
// The browser launch the caller's consent check approved; unset when no check ran.
const APPROVED_LAUNCH = getArg(BROWSER_ENDPOINT_FLAG);
const LIST_TARGETS = hasFlag('--list-targets');
const SELECTION = {
  browser: hasFlag('--browser'),
  browserFallback: hasFlag('--browser-fallback'),
  newTab: NEW_TAB,
  targetId: TARGET_ID,
  targetUrl: TARGET_URL,
  targetType: TARGET_TYPE,
  strict: hasFlag('--strict-target'),
  group: GROUP,
  groupIndex: GROUP_INDEX,
  port: PORT,
  preferredId: selectedTargetId(stateDirFor(process.cwd()), PORT),
};
const VERBOSE = process.env.CDP_VERBOSE === '1';
if (hasFlag('--stealth')) process.env.CDP_STEALTH = '1';
if (hasFlag('--no-stealth')) process.env.CDP_NO_STEALTH = '1';
if (hasFlag('--no-reload')) process.env.CDP_STEALTH_NO_RELOAD = '1';

const USAGE =
  '[CDP_RUNNER] Usage: node cdp-runner.mjs <script.mjs> [--port 9222] [--new-tab <url>] [--target <id>] [--group <name> [--group-index <n>]] [--target-url <pattern>] [--target-type <type>] [--list-targets] [--browser] [--keep-tab] [--stealth] [--no-reload] [--no-stealth]';
if (hasFlag('--help') || hasFlag('-h')) {
  console.log(USAGE);
  process.exit(0);
}

if (!Number.isSafeInteger(TIMEOUT) || TIMEOUT < 1) {
  console.error('[CDP_RUNNER] --timeout must be a positive integer');
  process.exit(2);
}

if (!scriptArg && !LIST_TARGETS) {
  console.error(USAGE);
  process.exit(1);
}

const [nodeMajor] = process.versions.node.split('.').map(Number);
if (nodeMajor < 24) {
  console.error(
    `[CDP_RUNNER] Node.js 24+ required (you have ${process.versions.node}). Native WebSocket is unavailable.`
  );
  process.exit(1);
}

const chrome = chromeEndpoint(PORT);

const createSession = (url: string, targetInfo: Payload) =>
  connectCDP(url, { targetInfo, timeoutMs: TIMEOUT });

let _cleanup: (() => Promise<void>) | null = null;
let _interrupted: ((signal: string) => void) | null = null;
function registerCleanup(fn: () => Promise<void>) {
  _cleanup = fn;
}

async function shutdown(signal: string) {
  console.error(`[CDP_RUNNER] ${signal} received - cleaning up...`);
  _interrupted?.(signal);
  if (_cleanup) {
    try {
      await _cleanup();
    } catch {}
  }
  process.exit(signal === 'SIGINT' ? 130 : 143);
}

process.on('SIGINT', () => shutdown('SIGINT'));
process.on('SIGTERM', () => shutdown('SIGTERM'));

async function probeChrome() {
  try {
    return await chrome.version();
  } catch (error) {
    const live = await liveSessions(stateDirFor(process.cwd()));
    console.error(
      `[CDP_RUNNER] ${noChromeMessage(PORT, probeFailure(error), live)}`
    );
    return process.exit(1);
  }
}

async function main() {
  const version = await probeChrome();
  const swapped = browserSwapRefusal(
    PORT,
    APPROVED_LAUNCH,
    version.webSocketDebuggerUrl
  );
  if (swapped) {
    console.error(`[CDP_RUNNER] ${swapped}`);
    process.exit(1);
  }
  if (VERBOSE) console.error(`[CDP_RUNNER] Chrome: ${version.Browser}`);
  const sessionMetaDir = sessionMetaDirFor(
    OCTOCODE_OUTPUT_BASE,
    ENV_SESSION_META_DIR,
    PORT
  );
  const sessionMetaFile = join(sessionMetaDir, 'session-metadata.json');
  const targetSnapshotFile = join(sessionMetaDir, 'targets-latest.json');

  // A run without a script never gets here unless it lists targets (checked at startup).
  if (LIST_TARGETS || !scriptArg) {
    await listTargets(
      chrome,
      {
        port: PORT,
        browser: version.Browser,
        session: { sessionMetaDir, sessionMetaFile, targetSnapshotFile },
      },
      line => console.log(line)
    );
    process.exit(0);
  }

  const { selected, notes } = await heldSelection(chrome, SELECTION);
  // Tab details print only once the browser is confirmed to be the approved launch.
  const refuseSwap = (refusal: string): never => {
    console.error(`[CDP_RUNNER] ${refusal}`);
    return process.exit(1);
  };
  if (selected.error !== undefined) {
    const swappedNow = await confirmBrowser(chrome, PORT, APPROVED_LAUNCH);
    if (swappedNow) refuseSwap(swappedNow);
    for (const line of notes) console.error(line);
    console.error(selected.error);
    process.exit(1);
  }
  const { targetWsUrl, targetInfo } = selected;
  const openedTabId = selected.openedTabId;
  const pendingNavigate = selected.pendingNavigate ?? null;

  if (!targetWsUrl) {
    const swappedNow = await confirmBrowser(chrome, PORT, APPROVED_LAUNCH);
    if (swappedNow) refuseSwap(swappedNow);
    console.error(
      `[CDP_RUNNER] Target ${targetInfo.id} has no webSocketDebuggerUrl (an external DevTools debugger may hold an exclusive attachment; close the external debugger, share via proxy, or pass connection.newTab / group)`
    );
    process.exit(1);
  }

  const connected = await createSession(targetWsUrl, targetInfo);
  // The port may have changed hands since the probe: the tab socket is open, so a browser that
  // still reports the approved launch now is the one it reached. Nothing is sent before this.
  const swappedLate = await confirmBrowser(chrome, PORT, APPROVED_LAUNCH);
  if (swappedLate) {
    connected.close();
    // A tab this call opened on the browser that took the port is closed again.
    if (openedTabId) await chrome.close(openedTabId);
    refuseSwap(swappedLate);
  }
  for (const line of notes) console.error(line);
  console.error(
    `${TARGET_SELECTED}${PORT}, target ${[targetInfo.id, targetInfo.url].join(' ')}`
  );
  // A tab already on another browser's DevTools endpoint runs no JS (see devtoolsPageRefusal). The
  // plan runner checks before each JS step itself, so a plan can still navigate such a tab away.
  const planRunner =
    resolve(process.cwd(), scriptArg) ===
    join(import.meta.dirname, 'cdp-checks/browser-execute.mjs');
  const devtoolsPage =
    !planRunner && (await devtoolsPageRefusal(targetInfo.url, PORT));
  if (devtoolsPage) {
    connected.close();
    console.error(`[ERROR] ${devtoolsPage}`);
    process.exit(1);
  }
  const cdp = attachSessionStore(
    attachSaveArtifact(
      Object.assign(
        attachForeground(connected, targetInfo, () =>
          createSession(version.webSocketDebuggerUrl, { type: 'browser' })
        ),
        { protocol: chrome.protocol, skillScriptsDir: import.meta.dirname }
      ),
      line => console.log(line)
    ),
    { sessionMetaDir, sessionMetaFile, targetSnapshotFile }
  );
  await applyStoredEmulation(cdp, PORT, process.cwd());
  if (targetInfo.type === 'page') {
    const visualGroup = resolveVisualGroupForTab(
      PORT,
      typeof targetInfo.id === 'string' ? targetInfo.id : undefined,
      process.cwd()
    );
    if (visualGroup) await installOctocodeTabUx(cdp, visualGroup);
  }

  const outputDir = ENV_OUTPUT_DIR || createRunDir(OCTOCODE_OUTPUT_BASE, PORT);
  const runLogFile = join(sessionMetaDir, 'run-history.json');
  const nowIso = new Date().toISOString();
  const baseMeta = {
    ...readJsonObject(sessionMetaFile),
    port: PORT,
    browser: version.Browser,
    lastConnectedAt: nowIso,
    outputDir,
    lastScript: scriptArg,
    currentTarget: {
      id: targetInfo.id ?? null,
      type: targetInfo.type ?? null,
      url: targetInfo.url ?? null,
      title: targetInfo.title ?? null,
      via: selectionVia(SELECTION),
    },
    lastSelection: {
      newTab: NEW_TAB || null,
      targetId: TARGET_ID || null,
      group: GROUP ? { name: GROUP, index: GROUP_INDEX } : null,
      targetUrl: TARGET_URL || null,
      targetType: TARGET_TYPE || null,
      keepTab: KEEP_TAB,
    },
    updatedAt: nowIso,
  };
  writeJson(sessionMetaFile, baseMeta);

  const currentTargets = await chrome.targets().catch(() => []);
  writeTargetSnapshot(targetSnapshotFile, {
    capturedAt: nowIso,
    port: PORT,
    targets: currentTargets,
    attachedId: targetInfo.id,
  });

  const finalizeRun = startRunHistory(runLogFile, {
    startedAt: nowIso,
    script: scriptArg,
    outputDir,
    target: baseMeta.currentTarget,
  });

  _interrupted = signal => {
    cdp.writeSessionMetadata({
      lastRunStatus: 'interrupted',
      lastError: signal,
    });
    finalizeRun('interrupted', { signal });
  };
  cdp.outputDir = outputDir;
  // A user script is raw by design: it cannot acknowledge, so only the scriptRefusal hard-stop set is
  // refused; needsAck is not enforced. This package's own modules (plans and recipes, which gate every
  // call themselves and carry the user's acknowledge) are not scripts and send everything.
  const ownModule = relative(
    import.meta.dirname,
    resolve(process.cwd(), scriptArg)
  );
  if (ownModule.startsWith('..') || isAbsolute(ownModule)) {
    const sendRaw = cdp.send.bind(cdp);
    cdp.send = <R extends Payload = Payload>(
      method: string,
      params?: object,
      sessionId?: string,
      options?: { timeoutMs?: number }
    ): Promise<R> => {
      const refusal = scriptRefusal(method);
      return refusal
        ? Promise.reject(new Error(refusal))
        : sendRaw<R>(method, params, sessionId, options);
    };
  }
  if (VERBOSE) {
    console.error(`[CDP_RUNNER] Output dir: ${outputDir}`);
    console.error(`[CDP_RUNNER] Session meta dir: ${sessionMetaDir}`);
    console.error(`[CDP_RUNNER] Connected - running ${scriptArg}`);
  }

  // Run code reaches only this port's browser (and its own pipe host): another DevTools listener on
  // loopback needs its own consent.
  restrictNetworkToLocalhost({
    allowedPort: PORT,
    pipeHostPort: readPipeHost(PORT)?.pipePort,
  });

  registerCleanup(async () => {
    cdp.close();
    if (openedTabId && !KEEP_TAB) {
      const closed = await chrome.close(openedTabId);
      console.error(
        `[CDP_RUNNER] Tab ${openedTabId} ${closed ? 'closed' : 'already gone'}`
      );
    } else if (openedTabId) console.log(keptTabNote(openedTabId));
  });

  // A run that cannot start: record why, release the tab and exit 1.
  const abort = async (
    message: string,
    lastError: string,
    error = lastError
  ): Promise<never> => {
    console.error(`[CDP_RUNNER] ${message}`);
    cdp.writeSessionMetadata({ lastRunStatus: 'error', lastError });
    finalizeRun('error', { error });
    await _cleanup?.();
    process.exit(1);
  };
  const scriptPath = resolve(process.cwd(), scriptArg);
  if (!existsSync(scriptPath))
    await abort(
      `Script not found: ${scriptPath}`,
      `Script not found: ${scriptPath}`
    );

  let mod: { run?: unknown; bound?: unknown };
  try {
    mod = await import(pathToFileURL(scriptPath).href);
  } catch (e) {
    await abort(`Failed to load script: ${errorMessage(e)}`, errorMessage(e));
    return;
  }
  const { run } = mod;
  if (typeof run !== 'function') {
    const missing =
      'Script must export: export async function run(cdp) { ... }';
    await abort(missing, missing, 'missing run(cdp) export');
    return;
  }

  // A recipe that bounds its run (a capture's *_TIMEOUT_MS) bounds the runner's own work on the
  // tab it opened too: the run's work on the page starts here, with the readiness check, so that
  // check and the navigation wait no later than the bound counted from here, and the recipe counts
  // its bound from here as well (one bound for the whole run on the page). The runner's startup
  // before it (process, Chrome probe, connection, recipe import) is no wait on the page; its
  // Chrome calls are bounded by --timeout.
  const runStartedAt = Date.now();
  const runBound = recipeBound(mod);
  const deadline = runBound === undefined ? undefined : runStartedAt + runBound;
  Object.assign(cdp, { runStartedAt });
  // Its finding goes to stdout, where the reply reads findings.
  if (openedTabId)
    await confirmTabLoaded(cdp, line => console.log(line), deadline);
  try {
    const currentUrl = await stealthThenNavigate(cdp, pendingNavigate, {
      log: line => console.log(line),
      note: line => console.error(line),
      deadline,
    });
    if (currentUrl) {
      cdp.targetInfo = { ...cdp.targetInfo, url: currentUrl };
      cdp.writeSessionMetadata({
        currentTarget: { ...baseMeta.currentTarget, url: currentUrl },
      });
    }
  } catch (stealthErr) {
    await abort(errorMessage(stealthErr), errorMessage(stealthErr));
  }

  let exitCode = 0;
  try {
    // Called on the module, as `mod.run(cdp)`, so a run that reads `this` keeps working.
    const value = await run.call(mod, cdp);
    // A user script's value returns to the caller; a recipe's stays in its own artifacts.
    if (process.env[SCRIPT_RESULT_FLAG] === '1')
      saveScriptResult(cdp.outputDir, value);
    exitCode = Number(process.exitCode) || 0;
    const status = exitCode === 0 ? 'success' : 'error';
    cdp.writeSessionMetadata({ lastRunStatus: status, lastExitCode: exitCode });
    finalizeRun(status, { exitCode });
    if (VERBOSE) console.error('[CDP_RUNNER] Script completed successfully');
  } catch (e) {
    exitCode = reportRunError(cdp, finalizeRun, e, console);
  } finally {
    await _cleanup?.();
    _cleanup = null;
  }

  if (process.exitCode && exitCode === 0) {
    exitCode = Number(process.exitCode);
    cdp.writeSessionMetadata({
      lastRunStatus: 'error',
      lastExitCode: exitCode,
    });
    finalizeRun('error', { exitCode });
  }
  process.exit(exitCode);
}

main().catch(async (e: unknown) => {
  console.error('[CDP_RUNNER_FATAL]', errorMessage(e));
  if (_cleanup) {
    try {
      await _cleanup();
    } catch {}
  }
  process.exit(1);
});
