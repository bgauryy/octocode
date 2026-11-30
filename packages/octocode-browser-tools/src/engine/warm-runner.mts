#!/usr/bin/env node
// Persistent `node --permission` sandboxed runner for high-frequency browser commands
// (`targets`, `run`, `cdp`, `snapshot`, `screenshot`). Each job gets a fresh output folder,
// fresh CDP WebSocket closed in `finally` (zero listener leaks), auto-exits on parent disconnect
// or 30s idle, and recycles automatically if RSS exceeds 384 MB.
import {
  closeSync,
  mkdirSync,
  openSync,
  readFileSync,
  writeSync,
} from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connectCDP, type Payload } from './cdp-connection.mjs';
import { urlSchemeRefusal } from './cdp-policy.mjs';
import { restrictNetworkToLocalhost } from './cdp-runner-guard.mjs';
import {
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
  confirmTabLoaded,
  listTargets,
  selectTarget,
  selectionVia,
  stealthThenNavigate,
} from './cdp-runner-targets.mjs';
import {
  run as runBrowserPlan,
  validatePlan,
} from './cdp-checks/browser-execute.mjs';
import { run as runScreenshot } from './cdp-checks/page-screenshot.mjs';
import { run as runSnapshot } from './cdp-checks/page-snapshot.mjs';
import { recipeEnv } from './cdp-checks/recipe-options.mjs';
import {
  cdpBrowserSelection,
  commonBooleans,
  commonValues,
  fail,
  json,
  optionValue,
  parse,
  runnerArgs,
} from './cli-options.mjs';
import { flagArgs } from './cli-flags.mjs';
import { applyStoredEmulation } from './emulation-state.mjs';
import { octocodeOutputBase, packageTmpDir } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';
import { pruneOldRunDirs } from './sandbox-staging.mjs';
import { originViolation, readSessionMeta } from './session-meta.mjs';
import {
  liveSessions,
  noChromeMessage,
  probeFailure,
  resolvePort,
  selectedTargetId,
  stateDirFor,
} from './session-registry.mjs';

export type WarmJobRequest = {
  id: number;
  command: 'targets' | 'run' | 'cdp' | 'snapshot' | 'screenshot';
  args: string[];
  stdin?: string;
  stdoutFile: string;
  stderrFile: string;
};

export type WarmJobResponse = {
  id: number;
  exitCode: number;
  stdoutBytes: number;
  stderrBytes: number;
  recycle: boolean;
};

const IDLE_EXIT_MS = 30_000;
const MAX_WARM_RSS_BYTES = 384 * 1024 * 1024;
const ENGINE_DIR = dirname(fileURLToPath(import.meta.url));
const RUNNER_PATH = join(ENGINE_DIR, 'cdp-runner.mjs');

restrictNetworkToLocalhost();

let idleTimer: NodeJS.Timeout | undefined;
const resetIdle = () => {
  clearTimeout(idleTimer);
  idleTimer = setTimeout(() => process.exit(0), IDLE_EXIT_MS);
  idleTimer.unref();
};
resetIdle();

process.on('disconnect', () => process.exit(0));
process.on('SIGINT', () => process.exit(130));
process.on('SIGTERM', () => process.exit(143));

function writeAll(fd: number, buf: Buffer): number {
  let offset = 0;
  while (offset < buf.length) {
    offset += writeSync(fd, buf, offset, buf.length - offset);
  }
  return buf.length;
}

function toBuffer(chunk: unknown, encoding?: BufferEncoding): Buffer {
  if (Buffer.isBuffer(chunk)) return chunk;
  if (chunk instanceof Uint8Array) return Buffer.from(chunk);
  return Buffer.from(String(chunk), encoding ?? 'utf8');
}

function assertAllowedCaptureFile(candidate: string, runsDir: string) {
  const resolved = resolve(candidate);
  const rel = relative(runsDir, resolved);
  if (rel.startsWith('..') || isAbsolute(rel))
    throw new Error(`Warm runner capture file must stay under ${runsDir}`);
  return resolved;
}

const logOut = (line: string) => {
  process.stdout.write(`${line}\n`);
};
const logErr = (line: string) => {
  process.stderr.write(`${line}\n`);
};

async function executeWarmCommand(job: WarmJobRequest): Promise<number> {
  let opts: ReturnType<typeof parse>['opts'];
  let positional: string[];
  try {
    ({ opts, positional } = parse(
      job.args,
      [
        ...commonValues,
        '--plan',
        '--json',
        '--params',
        '--options',
        '--enable',
        '--scope',
      ],
      [...commonBooleans, '--acknowledge']
    ));
    const maxPos = job.command === 'cdp' ? 1 : 0;
    if (positional.length > maxPos) fail('Unexpected positional argument');
    if (job.command === 'cdp') Object.assign(opts, cdpBrowserSelection(opts));
  } catch (error) {
    logErr(
      `[CDP_CLI] ${errorMessage(error)}\nUse --help or schema for the supported inputs.`
    );
    return 2;
  }

  const resolved = await resolvePort(
    optionValue(opts, '--port'),
    stateDirFor(process.cwd())
  );
  if (resolved.source === 'recorded') {
    logErr(
      `[CDP_CLI] No port given: using port ${resolved.port}, the newest live browser opened by this workspace. Pass connection.port to choose another.`
    );
  }
  const port = resolved.port;
  let runnerArgv: string[];
  try {
    runnerArgv = runnerArgs({ ...opts, '--port': port });
  } catch (error) {
    logErr(
      `[CDP_CLI] ${errorMessage(error)}\nUse --help or schema for the supported inputs.`
    );
    return 2;
  }

  let plan: unknown;
  let recipeOptionsEnv: Record<string, string> = {};
  if (job.command === 'run') {
    const planJson = optionValue(opts, '--json');
    const planOpt = optionValue(opts, '--plan');
    let rawPlan = '';
    try {
      rawPlan =
        planJson ??
        (planOpt === '-'
          ? (job.stdin ?? '')
          : planOpt
            ? readFileSync(planOpt, 'utf8')
            : '');
      plan = json(rawPlan, 'Plan');
      validatePlan(plan);
    } catch (error) {
      logErr(
        `[CDP_CLI] ${errorMessage(error)}\nUse --help or schema for the supported inputs.`
      );
      return 2;
    }
  } else if (job.command === 'cdp') {
    try {
      if (!positional[0]) fail('cdp needs Domain.method');
      const paramsOpt = optionValue(opts, '--params');
      const paramsRaw =
        paramsOpt === '-' ? (job.stdin ?? '{}') : (paramsOpt ?? '{}');
      plan = {
        steps: [
          {
            op: 'cdp',
            method: positional[0],
            params: json(paramsRaw, '--params'),
            ...(opts['--acknowledge'] ? { acknowledge: true } : {}),
            ...(opts['--enable'] === undefined
              ? {}
              : { enable: optionValue(opts, '--enable')!.split(',') }),
            ...(opts['--scope'] === undefined
              ? {}
              : { scope: optionValue(opts, '--scope') }),
          },
        ],
      };
      validatePlan(plan);
    } catch (error) {
      logErr(
        `[CDP_CLI] ${errorMessage(error)}\nUse --help or schema for the supported inputs.`
      );
      return 2;
    }
  } else if (job.command === 'snapshot' || job.command === 'screenshot') {
    const recipeName =
      job.command === 'snapshot' ? 'page-snapshot' : 'page-screenshot';
    const optionsText = optionValue(opts, '--options');
    try {
      const parsedOpts = optionsText ? json(optionsText, '--options') : {};
      if (
        !parsedOpts ||
        typeof parsedOpts !== 'object' ||
        Array.isArray(parsedOpts)
      )
        fail('--options needs an object');
      recipeOptionsEnv = recipeEnv(recipeName, parsedOpts);
    } catch (error) {
      logErr(
        `[CDP_CLI] ${errorMessage(error)}; use schema check ${recipeName}\nUse --help or schema for the supported inputs.`
      );
      return 2;
    }
  }

  const { getArg, hasFlag } = flagArgs(runnerArgv);
  const newTabUrl = getArg('--new-tab', '');
  const scheme = newTabUrl
    ? urlSchemeRefusal(newTabUrl, '--new-tab', null)
    : null;
  if (scheme) {
    logErr(`[CDP_SANDBOX] ${scheme}`);
    return 1;
  }
  const allowOrigins = readSessionMeta(port).allowOrigins;
  if (allowOrigins) {
    if (newTabUrl) {
      const violation = originViolation(newTabUrl, allowOrigins);
      if (violation) {
        logErr(`[CDP_SANDBOX] --new-tab: ${violation}`);
        return 1;
      }
    }
    if (plan !== undefined) {
      try {
        validatePlan(plan, { allowOrigins });
      } catch (error) {
        const message = errorMessage(error);
        if (message.includes('is not allowed for this session')) {
          logErr(`[CDP_SANDBOX] ${message}`);
          return 1;
        }
      }
    }
  }

  logErr(
    `[CDP_SANDBOX] sandboxed (warm node ${process.versions.node}, fs scoped, net/dns loopback-only)`
  );

  const octocodeBase = octocodeOutputBase();
  const runsDir = packageTmpDir(octocodeBase);
  mkdirSync(runsDir, { recursive: true, mode: 0o700 });
  const sessionMetaDir = sessionMetaDirFor(octocodeBase, null, port);
  const sessionMetaFile = join(sessionMetaDir, 'session-metadata.json');
  const targetSnapshotFile = join(sessionMetaDir, 'targets-latest.json');

  const chrome = chromeEndpoint(port);
  let version: { Browser: string; webSocketDebuggerUrl: string };
  try {
    version = await chrome.version();
  } catch (error) {
    const live = await liveSessions(stateDirFor(process.cwd()));
    logErr(`[CDP_RUNNER] ${noChromeMessage(port, probeFailure(error), live)}`);
    return 1;
  }

  if (job.command === 'targets') {
    await listTargets(
      chrome,
      {
        port,
        browser: version.Browser,
        session: { sessionMetaDir, sessionMetaFile, targetSnapshotFile },
      },
      logOut
    );
    return 0;
  }

  const timeout = Number(getArg('--timeout', '60000'));
  const keepTab = hasFlag('--keep-tab');
  const selection = {
    browser: hasFlag('--browser'),
    browserFallback: hasFlag('--browser-fallback'),
    newTab: newTabUrl,
    targetId: getArg('--target', ''),
    targetUrl: getArg('--target-url', ''),
    targetType: getArg('--target-type', ''),
    strict: hasFlag('--strict-target'),
    group: getArg('--group', ''),
    groupIndex: Number(getArg('--group-index', '0')),
    port,
    preferredId: selectedTargetId(stateDirFor(process.cwd()), port),
  };

  const prevStealth = process.env.CDP_STEALTH;
  const prevNoStealth = process.env.CDP_NO_STEALTH;
  const prevNoReload = process.env.CDP_STEALTH_NO_RELOAD;
  const prevArgv = process.argv;
  if (hasFlag('--stealth')) process.env.CDP_STEALTH = '1';
  else delete process.env.CDP_STEALTH;
  if (hasFlag('--no-stealth')) process.env.CDP_NO_STEALTH = '1';
  else delete process.env.CDP_NO_STEALTH;
  if (hasFlag('--no-reload')) process.env.CDP_STEALTH_NO_RELOAD = '1';
  else delete process.env.CDP_STEALTH_NO_RELOAD;

  try {
    let selected: Awaited<ReturnType<typeof selectTarget>>;
    try {
      selected = await selectTarget(chrome, selection, logErr);
    } catch (error) {
      logErr(`[CDP_RUNNER] ${errorMessage(error)}`);
      return 1;
    }
    if (selected.error !== undefined) {
      logErr(selected.error);
      return 1;
    }
    const { targetWsUrl, targetInfo, openedTabId } = selected;
    const pendingNavigate = selected.pendingNavigate ?? null;
    logErr(
      `[CDP_RUNNER] Using port ${port}, target ${[targetInfo.id, targetInfo.url].join(' ')}`
    );
    if (!targetWsUrl) {
      logErr(
        `[CDP_RUNNER] Target ${targetInfo.id} has no webSocketDebuggerUrl (an external DevTools debugger may hold an exclusive attachment; close the external debugger, share via proxy, or pass connection.newTab / group)`
      );
      return 1;
    }

    const createSession = (url: string, info: Payload) =>
      connectCDP(url, { targetInfo: info, timeoutMs: timeout });
    const connected = await createSession(targetWsUrl, targetInfo);
    const cdp = attachSessionStore(
      attachSaveArtifact(
        Object.assign(
          attachForeground(connected, targetInfo, () =>
            createSession(version.webSocketDebuggerUrl, { type: 'browser' })
          ),
          { protocol: chrome.protocol, skillScriptsDir: ENGINE_DIR }
        ),
        logOut
      ),
      { sessionMetaDir, sessionMetaFile, targetSnapshotFile }
    );

    const outputDir = createRunDir(octocodeBase);
    pruneOldRunDirs(runsDir, Date.now(), outputDir);
    const runLogFile = join(sessionMetaDir, 'run-history.json');
    const nowIso = new Date().toISOString();
    const scriptLabel =
      job.command === 'snapshot'
        ? 'cdp-checks/page-snapshot.mjs'
        : job.command === 'screenshot'
          ? 'cdp-checks/page-screenshot.mjs'
          : 'cdp-checks/browser-execute.mjs';
    const baseMeta = {
      ...readJsonObject(sessionMetaFile),
      port,
      browser: version.Browser,
      lastConnectedAt: nowIso,
      outputDir,
      lastScript: scriptLabel,
      currentTarget: {
        id: targetInfo.id ?? null,
        type: targetInfo.type ?? null,
        url: targetInfo.url ?? null,
        title: targetInfo.title ?? null,
        via: selectionVia(selection),
      },
      lastSelection: {
        newTab: selection.newTab || null,
        targetId: selection.targetId || null,
        group: selection.group
          ? { name: selection.group, index: selection.groupIndex }
          : null,
        targetUrl: selection.targetUrl || null,
        targetType: selection.targetType || null,
        keepTab,
      },
      updatedAt: nowIso,
    };
    writeJson(sessionMetaFile, baseMeta);

    const currentTargets = await chrome.targets().catch(() => []);
    writeTargetSnapshot(targetSnapshotFile, {
      capturedAt: nowIso,
      port,
      targets: currentTargets,
      attachedId: targetInfo.id,
    });
    const finalizeRun = startRunHistory(runLogFile, {
      startedAt: nowIso,
      script: scriptLabel,
      outputDir,
      target: baseMeta.currentTarget,
    });

    cdp.outputDir = outputDir;
    process.argv = [process.execPath, RUNNER_PATH, '--port', port];
    process.exitCode = undefined;

    let exitCode = 0;
    try {
      await applyStoredEmulation(cdp, port, process.cwd());
      if (openedTabId) await confirmTabLoaded(cdp, logErr);
      const currentUrl = await stealthThenNavigate(cdp, pendingNavigate, {
        log: logOut,
        note: logErr,
      });
      if (currentUrl) {
        cdp.targetInfo = { ...cdp.targetInfo, url: currentUrl };
        cdp.writeSessionMetadata({
          currentTarget: { ...baseMeta.currentTarget, url: currentUrl },
        });
      }

      if (job.command === 'snapshot') {
        await runSnapshot(cdp, { ...process.env, ...recipeOptionsEnv });
      } else if (job.command === 'screenshot') {
        await runScreenshot(cdp, { ...process.env, ...recipeOptionsEnv });
      } else {
        await runBrowserPlan(cdp, plan);
      }

      exitCode = Number(process.exitCode) || 0;
      const status = exitCode === 0 ? 'success' : 'error';
      cdp.writeSessionMetadata({
        lastRunStatus: status,
        lastExitCode: exitCode,
      });
      finalizeRun(status, { exitCode });
    } catch (error) {
      exitCode = reportRunError(cdp, finalizeRun, error, {
        log: logOut,
        error: logErr,
      });
    } finally {
      cdp.close();
      if (openedTabId && !keepTab) {
        const closed = await chrome.close(openedTabId);
        logErr(
          `[CDP_RUNNER] Tab ${openedTabId} ${closed ? 'closed' : 'already gone'}`
        );
      }
    }
    return exitCode;
  } finally {
    process.argv = prevArgv;
    process.exitCode = undefined;
    if (prevStealth === undefined) delete process.env.CDP_STEALTH;
    else process.env.CDP_STEALTH = prevStealth;
    if (prevNoStealth === undefined) delete process.env.CDP_NO_STEALTH;
    else process.env.CDP_NO_STEALTH = prevNoStealth;
    if (prevNoReload === undefined) delete process.env.CDP_STEALTH_NO_RELOAD;
    else process.env.CDP_STEALTH_NO_RELOAD = prevNoReload;
  }
}

const origStdoutWrite = process.stdout.write.bind(process.stdout);
const origStderrWrite = process.stderr.write.bind(process.stderr);

let jobChain = Promise.resolve();

process.on('message', (raw: unknown) => {
  const job = raw as WarmJobRequest;
  if (!job || typeof job !== 'object' || typeof job.id !== 'number') return;
  jobChain = jobChain.then(async () => {
    resetIdle();
    const runsDir = packageTmpDir(octocodeOutputBase());
    const outPath = assertAllowedCaptureFile(job.stdoutFile, runsDir);
    const errPath = assertAllowedCaptureFile(job.stderrFile, runsDir);
    const outFd = openSync(outPath, 'a', 0o600);
    const errFd = openSync(errPath, 'a', 0o600);
    let stdoutBytes = 0;
    let stderrBytes = 0;

    process.stdout.write = (
      chunk: unknown,
      encodingOrCb?: BufferEncoding | ((err?: Error | null) => void),
      cb?: (err?: Error | null) => void
    ) => {
      const enc = typeof encodingOrCb === 'string' ? encodingOrCb : undefined;
      const done = typeof encodingOrCb === 'function' ? encodingOrCb : cb;
      stdoutBytes += writeAll(outFd, toBuffer(chunk, enc));
      done?.(null);
      return true;
    };

    process.stderr.write = (
      chunk: unknown,
      encodingOrCb?: BufferEncoding | ((err?: Error | null) => void),
      cb?: (err?: Error | null) => void
    ) => {
      const enc = typeof encodingOrCb === 'string' ? encodingOrCb : undefined;
      const done = typeof encodingOrCb === 'function' ? encodingOrCb : cb;
      stderrBytes += writeAll(errFd, toBuffer(chunk, enc));
      done?.(null);
      return true;
    };

    let exitCode = 1;
    try {
      exitCode = await executeWarmCommand(job);
    } catch (error) {
      stderrBytes += writeAll(
        errFd,
        Buffer.from(`[CDP_RUNNER_FATAL] ${errorMessage(error)}\n`)
      );
      exitCode = 1;
    } finally {
      process.stdout.write = origStdoutWrite;
      process.stderr.write = origStderrWrite;
      closeSync(outFd);
      closeSync(errFd);
    }

    const recycle = process.memoryUsage().rss > MAX_WARM_RSS_BYTES;
    resetIdle();
    const reply: WarmJobResponse = {
      id: job.id,
      exitCode,
      stdoutBytes,
      stderrBytes,
      recycle,
    };
    process.send?.(reply);
    if (recycle) {
      setImmediate(() => process.exit(0));
    }
  });
});
