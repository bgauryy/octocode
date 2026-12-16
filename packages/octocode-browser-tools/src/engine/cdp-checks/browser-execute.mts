import { connectionOverrideNote, tabLastingNote } from '../cdp-policy.mjs';
import { persistentAction } from '../chrome-host-client.mjs';
import { redactPlanForEvidence } from './plan-redact.mjs';
import {
  readFileSync,
  writeFileSync,
  appendFileSync,
  closeSync,
} from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { run as monitor } from './live-har-monitor.mjs';
import { beforeWindow } from './capture-window.mjs';
import {
  startPlanDownloads,
  downloadedFilesOf,
  type CapturedDownloadRow,
} from './downloads-capture.mjs';
import { startHarReplay, type HarReplaySummary } from './har-replay.mjs';
import { createSourceMapResolver } from '../sourcemap-resolver.mjs';
import { jsonPointer, validatePlan } from './plan-validate.mjs';
import { frameScope, scopedSession } from './plan-scopes.mjs';
import { historyOps } from './plan-history-ops.mjs';
import { commitSave } from './plan-save.mjs';
import { pageOps } from './plan-page-ops.mjs';
import { captureOps } from './plan-capture-ops.mjs';
import {
  closeRouting,
  enableListener,
  enablePlanDomains,
  logQueryContinuation,
  protocolOps,
} from './plan-protocol-ops.mjs';
import {
  createWebMcpObserver,
  executeWebMcpStep,
  formatWebMcpLine,
} from './webmcp-observer.mjs';
import {
  connectCDP,
  type EventHandler,
  type Handler,
  type Payload,
  type Session,
  type WildcardHandler,
} from '../cdp-connection.mjs';
import { chromeEndpoint } from '../cdp-runner-targets.mjs';
import {
  DEVTOOLS_PROBE_MS,
  devtoolsPageRefusal,
} from '../cdp-runner-guard.mjs';
import { DEFAULT_PORT } from '../session-registry.mjs';
import {
  originAndPath,
  originViolation,
  readSessionMeta,
  updateSessionMeta,
} from '../session-meta.mjs';
import { pageOwner } from '../target-owner.mjs';
import { errorMessage } from '../error-message.mjs';
import type { CheckSession } from '../cdp-runner-session.mjs';
import type {
  DisposableScope,
  EventStream,
  FrameScopes,
  PlanScope,
  PlanState,
  PlanStep,
  StepRow,
} from './plan-types.mjs';

type FailureDiagnostics = {
  exceptions?: { text: string; source?: string }[];
  consoleErrors?: string[];
  /** Exceptions and console errors stamped before this run began (Chrome replays them on enable). */
  beforeWindow?: string[];
  failedRequests?: {
    status?: number;
    method?: string;
    url: string;
    errorText?: string;
  }[];
};

/** Why the plan stopped: the failed step, or a failure outside any step. */
type Failure = {
  step?: number;
  error: string;
  outcomeUncertain?: boolean;
  instruction?: string;
  diagnostics?: FailureDiagnostics;
};

export { DOM_ACTIONS } from './dom-config.mjs';
export { validatePlan } from './plan-validate.mjs';

const arg = (flag: string) => {
  const i = process.argv.indexOf(flag);
  return i < 0 ? null : process.argv[i + 1];
};
const ops = { ...pageOps, ...historyOps, ...captureOps, ...protocolOps };
const log = (line: string) => console.log(line);
const readPlanInput = () => {
  const file = arg('--plan');
  return JSON.parse(
    file ? readFileSync(file, 'utf8') : process.env.BROWSER_PLAN || 'null'
  );
};
const protocolErrorOf = (error: unknown) =>
  error instanceof Error && 'protocolError' in error
    ? error.protocolError
    : undefined;

/** Ops that run no page JS: they navigate, read protocol streams or wait for CDP events. */
const NO_PAGE_JS = new Set([
  'goto',
  'history',
  'reload',
  'listen',
  'waitEvent',
  'readStream',
  'protocol',
]);

/** Raw protocol methods that run code in the document (now or in its later loads). */
const CODE_METHODS = new Set([
  'Runtime.evaluate',
  'Runtime.callFunctionOn',
  'Runtime.compileScript',
  'Runtime.runScript',
  'Debugger.evaluateOnCallFrame',
  'Debugger.setScriptSource',
  'Page.addScriptToEvaluateOnNewDocument',
  'Page.addScriptToEvaluateOnLoad',
]);

/** True for a step that runs JS in its document: every op but the JS-free ones; a `cdp` op only for a code-running method. */
const runsPageJs = (step: { op: string; method?: unknown }) =>
  step.op === 'cdp'
    ? CODE_METHODS.has(String(step.method))
    : !NO_PAGE_JS.has(step.op);

/**
 * The URL of the document a step runs JS in: none on the browser target, an inline frame's own
 * URL, else the scope's target as Chrome reports it now (a page navigated by earlier JS reports
 * where it went), else the URL known at selection.
 */
async function scopeUrl(target: PlanScope): Promise<unknown> {
  // The browser target itself has no document; JS reaches a page only through a scoped session.
  if (target.targetInfo.type === 'browser') return undefined;
  if (target.targetInfo.frameId) return target.targetInfo.url;
  const live = await target
    .send<{ targetInfo?: { url?: string } }>('Target.getTargetInfo')
    .catch(() => null);
  return live?.targetInfo?.url || target.targetInfo.url;
}

/** What each plan event listener saw, for the run result. */
const eventCoverage = (streams: Map<string, EventStream>) =>
  [...streams.entries()].map(([id, stream]) => ({
    id,
    event: stream.event,
    observed: stream.observed,
    matched: stream.matched,
    artifact: stream.file,
    boundary: 'listener registration to flow completion',
  }));

/** PII-redacted summary of a native browser FedCM sign-in chooser dialog observed during `run`. */
type FedCmPromptSummary = {
  dialogId: string;
  dialogType: string;
  title: string;
  subtitle?: string;
  accountCount: number;
  open: boolean;
};

/** The run failure a step error records; a timeout leaves the step's outcome unknown. */
function stepFailure(
  error: unknown,
  step: PlanStep,
  index: number,
  openFedCm?: FedCmPromptSummary
): Failure {
  const message = errorMessage(error);
  const uncertain =
    error instanceof Error &&
    'outcomeUncertain' in error &&
    error.outcomeUncertain === true;
  const isTimeout =
    /timed out|CDP timeout|step deadline|step budget exhausted/i.test(message);
  if (openFedCm && isTimeout) {
    return {
      step: index + 1,
      error: message,
      outcomeUncertain: true,
      instruction: `Native FedCM sign-in chooser is open (${JSON.stringify(openFedCm.title || openFedCm.dialogType)}, ${openFedCm.accountCount} account(s)); ask the user to complete or dismiss sign-in before retrying.`,
    };
  }
  return {
    step: index + 1,
    error: message,
    ...(uncertain ||
    /CDP timeout|step deadline|step budget exhausted/.test(message)
      ? {
          outcomeUncertain:
            uncertain ||
            ['act', 'cdp', 'goto', 'history', 'reload', 'readStream'].includes(
              step.op
            ),
          instruction:
            'Inspect state before any retry; an acknowledged outcome is unavailable.',
        }
      : {}),
  };
}

/** Passively observes native FedCM sign-in dialogs without copying account emails or names. */
function createFedCmObserver(isPage: boolean, emit: (line: string) => void) {
  const prompts: FedCmPromptSummary[] = [];
  let boundSession: Session | null = null;
  const onShown = (params: Payload) => {
    const dialogId =
      typeof params?.dialogId === 'string' ? params.dialogId : '';
    const dialogType =
      typeof params?.dialogType === 'string'
        ? params.dialogType
        : 'AccountChooser';
    const title = typeof params?.title === 'string' ? params.title : '';
    const subtitle =
      typeof params?.subtitle === 'string' && params.subtitle
        ? params.subtitle
        : undefined;
    const accountCount = Array.isArray(params?.accounts)
      ? params.accounts.length
      : 0;
    prompts.push({
      dialogId,
      dialogType,
      title,
      ...(subtitle ? { subtitle } : {}),
      accountCount,
      open: true,
    });
    emit(
      `[FEDCM] dialogShown type=${dialogType} title=${JSON.stringify(title)} accounts=${accountCount}`
    );
  };
  const onClosed = (params: Payload) => {
    const closedId =
      typeof params?.dialogId === 'string' ? params.dialogId : '';
    for (const item of prompts) {
      if (!closedId || item.dialogId === closedId) item.open = false;
    }
  };
  return {
    async attach(session: Session) {
      if (!isPage) return;
      if (boundSession && boundSession !== session) {
        boundSession.off('FedCm.dialogShown', onShown);
        boundSession.off('FedCm.dialogClosed', onClosed);
      }
      boundSession = session;
      session.on('FedCm.dialogShown', onShown);
      session.on('FedCm.dialogClosed', onClosed);
      await session
        .send('FedCm.enable', { disableRejectionDelay: false })
        .catch(() => {});
    },
    openPrompt(): FedCmPromptSummary | undefined {
      return prompts.findLast(item => item.open);
    },
    summary() {
      return prompts.map(
        ({ dialogType, title, subtitle, accountCount, open }) => ({
          dialogType,
          title,
          ...(subtitle ? { subtitle } : {}),
          accountCount,
          open,
        })
      );
    },
    async dispose() {
      if (!boundSession) return;
      boundSession.off('FedCm.dialogShown', onShown);
      boundSession.off('FedCm.dialogClosed', onClosed);
      await boundSession.send('FedCm.disable').catch(() => {});
      boundSession = null;
    },
  };
}

const clipDiag = (s: string, max = 160) =>
  s.length > max ? `${s.slice(0, max - 1)}…` : s;

/**
 * Passive ring buffer of uncaught exceptions, console/log errors, and 4xx/5xx/failed requests
 * observed on the page target so failed `run` steps explain *why* an action/wait failed in 1 turn.
 * Entries Chrome stamped before the run began (replayed from earlier loads when Runtime or Log is
 * enabled) are kept apart under `beforeWindow`.
 */
function createDiagnosticsObserver(isPage: boolean, autoEnable: boolean) {
  const startedAt = Date.now();
  type RawExc = {
    text: string;
    scriptId?: string;
    url?: string;
    line?: number;
    col?: number;
  };
  const exceptions: RawExc[] = [];
  const consoleErrors: string[] = [];
  const earlier: string[] = [];
  const reqMethods = new Map<string, { method: string; url: string }>();
  const failedRequests: NonNullable<FailureDiagnostics['failedRequests']> = [];
  let bound: Session | null = null;

  const pushBounded = <T,>(arr: T[], item: T, cap = 5) => {
    if (arr.length >= cap) arr.shift();
    arr.push(item);
  };

  const onException = (p: Payload) => {
    const details = p?.exceptionDetails as Record<string, unknown> | undefined;
    if (!details) return;
    const excObj = details.exception as Record<string, unknown> | undefined;
    const desc =
      typeof excObj?.description === 'string'
        ? excObj.description.split('\n')[0]
        : typeof details.text === 'string'
          ? details.text
          : 'Uncaught exception';
    if (beforeWindow(startedAt, p)) return pushBounded(earlier, clipDiag(desc));
    const trace = details.stackTrace as
      { callFrames?: Record<string, unknown>[] } | undefined;
    const top = trace?.callFrames?.[0];
    pushBounded(exceptions, {
      text: clipDiag(desc),
      scriptId:
        typeof top?.scriptId === 'string'
          ? top.scriptId
          : typeof details.scriptId === 'string'
            ? details.scriptId
            : undefined,
      url:
        typeof top?.url === 'string' && top.url
          ? originAndPath(top.url)
          : typeof details.url === 'string' && details.url
            ? originAndPath(details.url)
            : undefined,
      line:
        typeof top?.lineNumber === 'number'
          ? top.lineNumber
          : typeof details.lineNumber === 'number'
            ? details.lineNumber
            : undefined,
      col:
        typeof top?.columnNumber === 'number'
          ? top.columnNumber
          : typeof details.columnNumber === 'number'
            ? details.columnNumber
            : undefined,
    });
  };

  const onConsole = (p: Payload) => {
    if (p?.type !== 'error') return;
    const args = Array.isArray(p.args)
      ? (p.args as Record<string, unknown>[])
      : [];
    const text = args
      .map(a =>
        typeof a.value === 'string' || typeof a.value === 'number'
          ? String(a.value)
          : typeof a.description === 'string'
            ? a.description.split('\n')[0]
            : ''
      )
      .filter(Boolean)
      .join(' ')
      .trim();
    if (text)
      pushBounded(
        beforeWindow(startedAt, p) ? earlier : consoleErrors,
        clipDiag(text)
      );
  };

  const onLog = (p: Payload) => {
    const entry = p?.entry as Record<string, unknown> | undefined;
    if (entry?.level !== 'error' || typeof entry.text !== 'string') return;
    // Skip browser-generated "Failed to load resource" lines when Network already records them.
    if (/Failed to load resource/i.test(entry.text)) return;
    pushBounded(
      beforeWindow(startedAt, p) ? earlier : consoleErrors,
      clipDiag(entry.text)
    );
  };

  const onReq = (p: Payload) => {
    const id = typeof p?.requestId === 'string' ? p.requestId : '';
    const req = p?.request as Record<string, unknown> | undefined;
    if (!id || !req || typeof req.url !== 'string') return;
    if (reqMethods.size >= 200) {
      const oldest = reqMethods.keys().next().value;
      if (oldest !== undefined) reqMethods.delete(oldest);
    }
    reqMethods.set(id, {
      method: typeof req.method === 'string' ? req.method : 'GET',
      url: originAndPath(req.url),
    });
  };

  const onResp = (p: Payload) => {
    const resp = p?.response as Record<string, unknown> | undefined;
    const status = typeof resp?.status === 'number' ? resp.status : 0;
    if (status < 400) return;
    const id = typeof p?.requestId === 'string' ? p.requestId : '';
    const prior = reqMethods.get(id);
    const rawUrl = typeof resp?.url === 'string' ? resp.url : '';
    const url = rawUrl ? originAndPath(rawUrl) : (prior?.url ?? '');
    if (!url || url.endsWith('/favicon.ico')) return;
    pushBounded(failedRequests, {
      status,
      ...(prior?.method ? { method: prior.method } : {}),
      url: clipDiag(url, 120),
    });
  };

  const onFail = (p: Payload) => {
    if (p?.canceled === true) return;
    const id = typeof p?.requestId === 'string' ? p.requestId : '';
    const prior = reqMethods.get(id);
    if (!prior?.url || prior.url.endsWith('/favicon.ico')) return;
    pushBounded(failedRequests, {
      method: prior.method,
      url: clipDiag(prior.url, 120),
      ...(typeof p?.errorText === 'string' && p.errorText
        ? { errorText: clipDiag(p.errorText, 80) }
        : {}),
    });
  };

  const detachFrom = (s: Session) => {
    s.off('Runtime.exceptionThrown', onException);
    s.off('Runtime.consoleAPICalled', onConsole);
    s.off('Log.entryAdded', onLog);
    s.off('Network.requestWillBeSent', onReq);
    s.off('Network.responseReceived', onResp);
    s.off('Network.loadingFailed', onFail);
  };

  return {
    async attach(session: Session) {
      if (!isPage) return;
      if (bound && bound !== session) detachFrom(bound);
      bound = session;
      session.on('Runtime.exceptionThrown', onException);
      session.on('Runtime.consoleAPICalled', onConsole);
      session.on('Log.entryAdded', onLog);
      session.on('Network.requestWillBeSent', onReq);
      session.on('Network.responseReceived', onResp);
      session.on('Network.loadingFailed', onFail);
      if (autoEnable) {
        await session.send('Runtime.enable').catch(() => {});
        await session.send('Log.enable').catch(() => {});
        await session
          .send('Network.enable', { maxPostDataSize: 0 })
          .catch(() => {});
      }
    },
    resetStep() {
      exceptions.length = 0;
      consoleErrors.length = 0;
      earlier.length = 0;
      failedRequests.length = 0;
    },
    async collect(session: Session): Promise<FailureDiagnostics | undefined> {
      if (
        !exceptions.length &&
        !consoleErrors.length &&
        !earlier.length &&
        !failedRequests.length
      ) {
        return undefined;
      }
      let maps: Awaited<ReturnType<typeof createSourceMapResolver>> | null =
        null;
      if (exceptions.some(e => e.scriptId && e.line !== undefined)) {
        try {
          maps = await createSourceMapResolver(session);
          await maps.settle(350);
        } catch {
          maps = null;
        }
      }
      const resolvedExceptions = exceptions.map(e => {
        const orig =
          maps && e.scriptId && e.line !== undefined
            ? maps.resolve(e.scriptId, e.line, e.col ?? 0)
            : null;
        const loc = orig?.source
          ? `${orig.source}:${orig.line}:${orig.col}`
          : e.url && e.line !== undefined
            ? `${e.url}:${e.line + 1}`
            : e.url;
        return {
          text: e.text,
          ...(loc ? { source: clipDiag(loc, 120) } : {}),
        };
      });
      return {
        ...(resolvedExceptions.length
          ? { exceptions: resolvedExceptions }
          : {}),
        ...(consoleErrors.length ? { consoleErrors: [...consoleErrors] } : {}),
        ...(earlier.length ? { beforeWindow: [...earlier] } : {}),
        ...(failedRequests.length
          ? { failedRequests: [...failedRequests] }
          : {}),
      };
    },
    dispose() {
      if (bound) detachFrom(bound);
      bound = null;
    },
  };
}

/** The port's allowlist (open --allow-origin), if one was set for the browser this run drives. */
const sessionAllowOrigins = () =>
  readSessionMeta(arg('--port') ?? '9222').allowOrigins;

type FrameNode = {
  frame?: { id?: string; url?: string; parentId?: string };
  childFrames?: FrameNode[];
};

const isNeutralFrameUrl = (url: string) =>
  !url || url === 'about:blank' || url === 'about:srcdoc';

function checkAllowedOriginUrl(
  href: unknown,
  allowOrigins: readonly string[],
  child = false
): Error | null {
  if (typeof href !== 'string' || isNeutralFrameUrl(href)) return null;
  const violation = originViolation(href, allowOrigins);
  if (!violation) return null;
  return new Error(
    `${child ? 'A child frame' : 'The page'} navigated outside the allowlist to ${href}. ${violation}`
  );
}

/** Tracks mid-step frame navigations so transient redirects outside allowOrigins cannot slip past post-step checks. */
async function attachOriginGuard(
  cdp: CheckSession,
  allowOrigins: readonly string[] | undefined
) {
  if (!allowOrigins || cdp.targetInfo.type !== 'page') {
    return {
      resetStep() {},
      consume(): Error | null {
        return null;
      },
      dispose() {},
    };
  }
  let captured: Error | null = null;
  const onFrameNavigated = (params: Payload) => {
    const frame = params?.frame as
      { url?: string; parentId?: string } | undefined;
    captured ??= checkAllowedOriginUrl(
      frame?.url,
      allowOrigins,
      Boolean(frame?.parentId)
    );
  };
  const onWithinDocument = (params: Payload) => {
    captured ??= checkAllowedOriginUrl(params?.url, allowOrigins, false);
  };
  cdp.on('Page.frameNavigated', onFrameNavigated);
  cdp.on('Page.navigatedWithinDocument', onWithinDocument);
  await cdp.send('Page.enable').catch(() => {});
  return {
    resetStep() {
      captured = null;
    },
    consume() {
      const err = captured;
      captured = null;
      return err;
    },
    dispose() {
      cdp.off('Page.frameNavigated', onFrameNavigated);
      cdp.off('Page.navigatedWithinDocument', onWithinDocument);
    },
  };
}

/** Fails when the page, any child frame/OOPIF, or any popup opened by this target reached a URL outside allowOrigins. */
async function assertStayedOnAllowedOrigins(
  cdp: CheckSession,
  allowOrigins: readonly string[],
  midStepViolation: Error | null
) {
  if (midStepViolation) throw midStepViolation;
  if (cdp.targetInfo.type !== 'page') return;
  const reached = await cdp.send('Runtime.evaluate', {
    expression:
      "typeof document !== 'undefined' && document.querySelectorAll ? { href: location.href, frames: Array.from(document.querySelectorAll('iframe[src], frame[src]'), el => el.src).filter(Boolean) } : location.href",
    returnByValue: true,
  });
  const evalVal = reached.result?.value;
  const topHref =
    typeof evalVal === 'string'
      ? evalVal
      : (evalVal as { href?: unknown } | undefined)?.href;
  const topError = checkAllowedOriginUrl(topHref, allowOrigins, false);
  if (topError) throw topError;
  const domFrames = Array.isArray(
    (evalVal as { frames?: unknown[] } | undefined)?.frames
  )
    ? ((evalVal as { frames: unknown[] }).frames ?? [])
    : [];
  for (const frameSrc of domFrames) {
    const srcError = checkAllowedOriginUrl(frameSrc, allowOrigins, true);
    if (srcError) throw srcError;
  }

  const frameIds = new Set<string>();
  const treePayload = await cdp.send('Page.getFrameTree').catch(() => null);
  const walkFrames = (node: FrameNode | undefined, depth: number) => {
    if (!node) return;
    if (typeof node.frame?.id === 'string') frameIds.add(node.frame.id);
    const frameError = checkAllowedOriginUrl(
      node.frame?.url,
      allowOrigins,
      depth > 0 || Boolean(node.frame?.parentId)
    );
    if (frameError) throw frameError;
    for (const child of node.childFrames ?? []) walkFrames(child, depth + 1);
  };
  walkFrames((treePayload as { frameTree?: FrameNode } | null)?.frameTree, 0);

  const targetsPayload = await cdp.send('Target.getTargets').catch(() => null);
  type TargetRow = {
    targetId: string;
    type: string;
    url?: string;
    parentId?: string;
    openerId?: string;
  };
  const targetInfos = (targetsPayload as { targetInfos?: TargetRow[] } | null)
    ?.targetInfos;
  const pageTargetId =
    typeof cdp.targetInfo.id === 'string' ? cdp.targetInfo.id : '';
  for (const info of targetInfos ?? []) {
    const isOwnedFrame =
      info.type === 'iframe' &&
      Boolean(
        (pageTargetId &&
          pageOwner(targetInfos ?? [], info)?.targetId === pageTargetId) ||
        (info.parentId && frameIds.has(info.parentId)) ||
        (info.targetId && frameIds.has(info.targetId))
      );
    const isOwnedPopup =
      info.type === 'page' &&
      Boolean(pageTargetId && info.openerId === pageTargetId);
    if (!isOwnedFrame && !isOwnedPopup) continue;
    const targetError = checkAllowedOriginUrl(info.url, allowOrigins, true);
    if (targetError) throw targetError;
  }
}

export async function run(connection: CheckSession, input?: unknown) {
  const allowOrigins = sessionAllowOrigins();
  const plan = validatePlan(input ?? readPlanInput(), { allowOrigins });
  const planArtifact = connection.saveArtifact(
    'browser-plan.json',
    redactPlanForEvidence(plan)
  ).file;
  const journalArtifact = join(connection.outputDir, 'browser-steps.jsonl');
  writeFileSync(journalArtifact, '', { mode: 0o600, flag: 'wx' });
  console.log(`[ARTIFACT] STEPS ${journalArtifact}`);
  const journal = (row: StepRow) =>
    appendFileSync(journalArtifact, `${JSON.stringify(row)}\n`);
  let stepDeadline: number | null = null;
  const explicitPort = arg('--port');
  let activeTransport: Session = connection;
  const reboundTransports: Session[] = [];
  const rootListeners = new Map<string, Set<Handler>>();
  const knownPageIds = new Set<string>(
    typeof connection.targetInfo.id === 'string' && connection.targetInfo.id
      ? [connection.targetInfo.id]
      : []
  );
  const scopes: FrameScopes = new Map();
  /** Which loopback host:port answered as a DevTools browser, probed once per run. */
  const devtoolsVerdicts = new Map<string, Promise<boolean>>();
  const passivePageEligible =
    connection.targetInfo.type === 'page' &&
    Boolean(connection.targetInfo.webSocketDebuggerUrl) &&
    !plan.steps.some(
      (s: { op?: string; session?: unknown }) =>
        s.op === 'listen' || s.op === 'cdp' || Boolean(s.session)
    );
  const fedcmObserver = createFedCmObserver(
    connection.targetInfo.type === 'page',
    log
  );
  const webmcpObserver = createWebMcpObserver(passivePageEligible);
  const diagObserver = createDiagnosticsObserver(
    connection.targetInfo.type === 'page',
    passivePageEligible
  );
  let capturedDownloads: CapturedDownloadRow[] = [];
  let harReplaySummary: HarReplaySummary | null = null;
  let rebindInFlight: Promise<boolean> | null = null;

  const isSwapDisconnect = (msg: string) =>
    /CDP connection closed|WebSocket is not open|Target closed|Session closed|Inspected target navigated or closed/i.test(
      msg
    );

  const bindConnection = (transport: Session): CheckSession => {
    const isRoot = transport === connection;
    const currentTransport = () => (isRoot ? activeTransport : transport);
    const wrapped: CheckSession = {
      ...connection,
      ...transport,
      outputDir: connection.outputDir,
      on(event: string, fn: EventHandler | WildcardHandler) {
        if (isRoot && event !== '*') {
          let set = rootListeners.get(event);
          if (!set) rootListeners.set(event, (set = new Set()));
          set.add(fn as Handler);
        }
        if (event === '*') currentTransport().on('*', fn as WildcardHandler);
        else currentTransport().on(event, fn as Handler);
      },
      off(event: string, fn: EventHandler | WildcardHandler) {
        if (isRoot && event !== '*')
          rootListeners.get(event)?.delete(fn as Handler);
        if (event === '*') currentTransport().off('*', fn as WildcardHandler);
        else currentTransport().off(event, fn as Handler);
      },
      foreground() {
        return this.send('Page.bringToFront');
      },
      send(
        method: string,
        params?: Payload,
        sessionId?: string,
        options?: { timeoutMs?: number }
      ) {
        const remaining =
          stepDeadline === null ? Infinity : stepDeadline - Date.now();
        if (remaining <= 0)
          return Promise.reject(
            new Error(`Browser step deadline exceeded before ${method}`)
          );
        const commandMs =
          options?.timeoutMs ?? plan.commandMs ?? plan.waitMs ?? 8000;
        const timeoutMs = Math.min(commandMs, remaining);
        const invoke = () =>
          currentTransport().send(method, params, sessionId, { timeoutMs });
        const request = invoke().catch(async (err: unknown) => {
          if (
            isRoot &&
            sessionId === undefined &&
            explicitPort &&
            connection.targetInfo.type === 'page' &&
            isSwapDisconnect(errorMessage(err)) &&
            (await tryRebindPrerenderSwap())
          ) {
            if (method.startsWith('Input.')) return {};
            const retryLeft =
              stepDeadline === null
                ? commandMs
                : Math.max(250, stepDeadline - Date.now());
            return currentTransport().send(method, params, undefined, {
              timeoutMs: Math.min(commandMs, retryLeft),
            });
          }
          throw err;
        });
        // The step budget, not the command limit, cut this request short.
        return remaining < commandMs
          ? request.catch((error: unknown) => {
              throw errorMessage(error).startsWith('CDP timeout')
                ? new Error(
                    `Browser step budget exhausted during ${method}: no reply within the step's remaining ${Math.round(remaining)}ms (command limit ${commandMs}ms); the page or browser did not answer, so check it is reachable, or raise timeoutMs if it is only slow`,
                    { cause: error }
                  )
                : error;
            })
          : request;
      },
    };
    return wrapped;
  };
  const cdp = bindConnection(connection);

  async function tryRebindPrerenderSwap(): Promise<boolean> {
    if (!explicitPort || connection.targetInfo.type !== 'page') return false;
    if (rebindInFlight) return rebindInFlight;
    rebindInFlight = (async () => {
      const oldId =
        typeof cdp.targetInfo.id === 'string' ? cdp.targetInfo.id : '';
      for (let poll = 0; poll < 5; poll++) {
        const all = await chromeEndpoint(explicitPort)
          .targets()
          .catch(() => []);
        const livePages = all.filter(
          t =>
            t.type === 'page' &&
            t.subtype !== 'prerender' &&
            Boolean(t.webSocketDebuggerUrl)
        );
        if (oldId && livePages.some(t => t.id === oldId)) return false;
        const freshPages = livePages.filter(t => !knownPageIds.has(t.id));
        const promoted =
          freshPages.length === 1
            ? freshPages[0]
            : freshPages.length === 0 && livePages.length === 1
              ? livePages[0]
              : undefined;
        if (promoted?.webSocketDebuggerUrl) {
          try {
            const nextSession = await connectCDP(
              promoted.webSocketDebuggerUrl,
              {
                targetInfo: promoted,
              }
            );
            reboundTransports.push(nextSession);
            for (const [event, handlers] of rootListeners) {
              for (const fn of handlers) nextSession.on(event, fn);
            }
            activeTransport = nextSession;
            knownPageIds.add(promoted.id);
            cdp.targetInfo = {
              ...cdp.targetInfo,
              id: promoted.id,
              url: promoted.url,
              title: promoted.title,
            };
            for (const entry of scopes.values()) entry.scope.dispose();
            scopes.clear();
            await nextSession.send('Page.enable').catch(() => {});
            await fedcmObserver.attach(nextSession);
            await webmcpObserver.attach(nextSession);
            await diagObserver.attach(nextSession);
            if (oldId) {
              try {
                const meta = readSessionMeta(explicitPort);
                if (meta.groups) {
                  let changed = false;
                  const nextGroups = Object.fromEntries(
                    Object.entries(meta.groups).map(([name, ids]) => {
                      const idx = ids.indexOf(oldId);
                      if (idx < 0) return [name, ids];
                      changed = true;
                      const copy = [...ids];
                      copy[idx] = promoted.id;
                      return [name, copy];
                    })
                  );
                  if (changed)
                    updateSessionMeta(explicitPort, { groups: nextGroups });
                }
              } catch {
                // Sandbox may forbid writing browser-state; in-memory rebind still holds.
              }
            }
            log(
              `[PROGRESS] BROWSER rebound prerender swap ${oldId || 'page'} -> ${promoted.id} (${promoted.url})`
            );
            return true;
          } catch {
            return false;
          }
        }
        await sleep(40);
      }
      return false;
    })().finally(() => {
      rebindInFlight = null;
    });
    return rebindInFlight;
  }

  const results: StepRow[] = [],
    sessionScopes = new Map<string, DisposableScope>(),
    streams = new Map<string, EventStream>(),
    artifacts = new Map<unknown, string>();
  let failure: Failure | null = null;
  // Optional steps that failed; the plan went on past them.
  const failedOptionalSteps: Failure[] = [];
  const started = Date.now();
  // A { $step | $event, pointer } reference resolves to the value it selects.
  const unavailable = (
    step: unknown,
    event: unknown,
    pointer: unknown,
    source?: unknown
  ) => {
    const tried = JSON.stringify(pointer ?? ''),
      n = JSON.stringify(step);
    const shape =
      'use {"$step": N, "pointer": "/root/nodeId"}: the pointer is relative to that step\'s raw CDP response, as Chrome returns it (DOM.getDocument: /root/nodeId; Runtime.evaluate: /result/objectId), with nothing added around it';
    if (step === undefined)
      return new Error(
        `Result reference is unavailable: event ${JSON.stringify(event)} has no matched event yet (pointer ${tried})`
      );
    if (source === undefined)
      return new Error(
        `Result reference is unavailable: step ${JSON.stringify(step)} has no saved result (steps with results: ${[...artifacts.keys()].join(', ') || 'none'}); ${shape}`
      );
    const keys =
      source && typeof source === 'object' && !Array.isArray(source)
        ? Object.keys(source)
        : [];
    return new Error(
      `Result reference is unavailable: step ${n}, pointer ${tried} selects nothing; top-level keys of step ${n}'s result: ${keys.slice(0, 12).join(', ') || (Array.isArray(source) ? 'an array' : 'none')}${keys.length > 12 ? `, … (${keys.length} in all)` : ''}; ${shape}`
    );
  };
  const resolveReference = (
    step: unknown,
    event: unknown,
    pointer: unknown
  ) => {
    const artifact = step !== undefined ? artifacts.get(step) : undefined;
    if (step !== undefined && artifact === undefined)
      throw unavailable(step, event, pointer);
    const source =
      artifact !== undefined
        ? JSON.parse(readFileSync(artifact, 'utf8'))
        : typeof event === 'string'
          ? streams.get(event)?.last
          : undefined;
    const selected = jsonPointer(source, pointer ?? '');
    if (selected === undefined) throw unavailable(step, event, pointer, source);
    return selected;
  };
  const resolveParams = (value: unknown): unknown => {
    if (!value || typeof value !== 'object') return value;
    const step: unknown = Reflect.get(value, '$step'),
      event: unknown = Reflect.get(value, '$event');
    if (step !== undefined || event !== undefined) {
      return resolveReference(step, event, Reflect.get(value, 'pointer'));
    }
    return Array.isArray(value)
      ? value.map(resolveParams)
      : Object.fromEntries(
          Object.entries(value).map(([k, v]) => [k, resolveParams(v)])
        );
  };
  const state: PlanState = {
    plan,
    connection,
    cdp,
    streams,
    pendingListeners: [],
    sessionOwners: new Map(),
    bindConnection,
    artifacts,
    protocol: null,
    resolveParams,
    log,
  };
  const activateListeners = async () => {
    for (const listener of state.pendingListeners.splice(0)) {
      const previousDeadline = stepDeadline;
      stepDeadline = listener.deadline;
      try {
        await enableListener(state, listener);
        listener.row.status = 'complete';
      } finally {
        stepDeadline = previousDeadline;
        listener.row.finishedAt = new Date().toISOString();
        journal(listener.row);
      }
    }
  };
  const execute = async () => {
    if (explicitPort && connection.targetInfo.type === 'page') {
      const initialPages = await chromeEndpoint(explicitPort)
        .targets()
        .catch(() => []);
      for (const page of initialPages) {
        if (page.type === 'page' && page.subtype !== 'prerender')
          knownPageIds.add(page.id);
      }
    }
    await fedcmObserver.attach(activeTransport);
    await webmcpObserver.attach(activeTransport);
    await diagObserver.attach(activeTransport);
    const originGuard = await attachOriginGuard(cdp, allowOrigins);
    try {
      await enablePlanDomains(state);
      for (const [index, step] of plan.steps.entries()) {
        // Enabling can synchronously replay multiple event types. Install the whole
        // consecutive listen group before enabling, then enable before its trigger.
        if (step.op !== 'listen') await activateListeners();
        originGuard.resetStep();
        const minDurationMs = (step.ms ?? 0) + (step.holdMs ?? 0);
        const timeout =
            step.timeoutMs ??
            Math.max(
              plan.waitMs ?? 8000,
              minDurationMs ? minDurationMs + 4000 : 0
            ),
          row: StepRow = {
            index: index + 1,
            op: step.op,
            status: 'running',
            ...(step.optional ? { optional: true } : {}),
            startedAt: new Date().toISOString(),
          };
        journal(row);
        results.push(row);
        console.log(
          `[PROGRESS] BROWSER step=${index + 1}/${plan.steps.length} op=${step.op}`
        );
        const exitBefore = process.exitCode;
        const stepStarted = Date.now();
        stepDeadline = stepStarted + timeout;
        const progress = setInterval(
          () =>
            console.log(
              `[PROGRESS] BROWSER step=${index + 1} op=${step.op} elapsedMs=${Date.now() - stepStarted}`
            ),
          1000
        );
        try {
          let target: PlanScope = step.frame
            ? await frameScope(cdp, step.frame, {
                timeoutMs: timeout,
                scopes,
                log,
                allowInline: step.op !== 'listen',
              })
            : cdp;
          if (step.session !== undefined) {
            const sessionId = resolveParams(step.session);
            if (typeof sessionId !== 'string' || !sessionId)
              throw new Error('Session reference is not an id');
            let scope = sessionScopes.get(sessionId);
            if (!scope) {
              scope = scopedSession(
                state.sessionOwners.has(sessionId)
                  ? bindConnection(state.sessionOwners.get(sessionId)!)
                  : cdp,
                { targetId: null, type: 'session' },
                sessionId
              );
              sessionScopes.set(sessionId, scope);
            }
            target = scope;
          }
          row.targetId = target.targetInfo.id;
          row.source = {
            selectedUrl: target.targetInfo.url ?? null,
            frameId: target.targetInfo.frameId ?? null,
          };
          if (target.targetInfo.sessionId)
            row.sessionId = target.targetInfo.sessionId;
          // A URL built at run time can take the page to another browser's DevTools endpoint:
          // no JS runs in such a document (see devtoolsPageRefusal).
          if (runsPageJs(step)) {
            const refusal = await devtoolsPageRefusal(
              await scopeUrl(target),
              explicitPort ?? DEFAULT_PORT,
              devtoolsVerdicts,
              Math.min(timeout, DEVTOOLS_PROBE_MS)
            );
            if (refusal) throw new Error(refusal);
          }
          const current = { step, index, timeout, row, target };
          if (step.op === 'webmcp') {
            await executeWebMcpStep(state, current, () =>
              webmcpObserver.tools()
            );
          } else {
            await (ops[step.op] ?? protocolOps.protocol)(state, current);
          }
          if (allowOrigins)
            await assertStayedOnAllowedOrigins(
              cdp,
              allowOrigins,
              originGuard.consume()
            );
          commitSave(state, current);
          if (row.status !== 'pending') row.status = 'complete';
        } catch (error) {
          const protocolError = protocolErrorOf(error);
          if (protocolError)
            row.artifact = cdp.saveArtifact(
              `protocol-error-${index + 1}.json`,
              protocolError
            ).file;
          row.status = 'failed';
          row.error = errorMessage(error);
          const failed = stepFailure(
            error,
            step,
            index,
            fedcmObserver.openPrompt()
          );
          if (!step.optional) {
            const diagnostics = await diagObserver.collect(activeTransport);
            if (diagnostics) {
              failed.diagnostics = diagnostics;
              console.log(`[DIAGNOSTICS] ${JSON.stringify(diagnostics)}`);
            }
            failure = failed;
            break;
          }
          // A recipe behind the step may have marked the process failed; the plan went on.
          process.exitCode = exitBefore;
          failedOptionalSteps.push(failed);
          if (step.optional === 'break') break;
        } finally {
          stepDeadline = null;
          clearInterval(progress);
          const capturedAt = new Date().toISOString();
          if (row.status !== 'pending') row.finishedAt = capturedAt;
          row.source = {
            ...row.source,
            ...(row.condition?.url ? { url: row.condition.url } : {}),
            capturedAt,
          };
          journal(row);
        }
      }
      if (!failure) await activateListeners();
      // A last step that only set per-connection state leaves nothing behind for the next call.
      const last = plan.steps.at(-1);
      const note =
        !failure &&
        last?.op === 'cdp' &&
        last.method &&
        !persistentAction(last.method, last.scope) &&
        connectionOverrideNote(last.method);
      if (note) log(note);
      const lasting = tabLastingNote(
        plan.steps.map(step => (step.op === 'cdp' ? step.method : undefined))
      );
      if (lasting) log(lasting);
    } finally {
      originGuard.dispose();
    }
  };
  const downloadCapture = plan.observe?.downloads
    ? await startPlanDownloads(cdp, cdp.outputDir, log)
    : null;
  const harReplay = plan.routeFromHar
    ? await startHarReplay(cdp, plan.routeFromHar, cdp.outputDir, log)
    : null;
  try {
    if (plan.observe?.network)
      await monitor(connection, {
        onReady: execute,
        monitorMs: plan.observe.afterMs ?? 0,
        url: '',
      });
    else {
      await execute();
      const afterMs = plan.observe?.afterMs ?? 0;
      if (afterMs) {
        log(`[PROGRESS] BROWSER observing afterMs=${afterMs}`);
        await sleep(afterMs);
      }
    }
  } catch (error) {
    failure ??= { error: errorMessage(error) };
  } finally {
    if (harReplay) {
      harReplaySummary = await harReplay.finish().catch(() => null);
    }
    if (downloadCapture) {
      capturedDownloads = await downloadCapture.finish().catch(() => []);
    }
    for (const listener of state.pendingListeners.splice(0)) {
      listener.row.status = 'incomplete';
      listener.row.note =
        'Listener installed; automatic domain enabling did not run because the plan stopped.';
      listener.row.finishedAt = new Date().toISOString();
      journal(listener.row);
    }
    for (const stream of streams.values()) {
      stream.target.off(stream.event, stream.handler);
      closeSync(stream.fd);
      logQueryContinuation(log, 'EVENTS', stream.file);
    }
    closeRouting(state);
    for (const scope of sessionScopes.values()) scope.dispose();
    for (const { scope, sessionId } of scopes.values()) {
      scope.dispose();
      if (sessionId)
        await cdp
          .send('Target.detachFromTarget', { sessionId })
          .catch(() => {});
    }
    await webmcpObserver.syncFallback();
    const fedcmPrompts = fedcmObserver.summary();
    const webmcpTools = webmcpObserver.summaries();
    await fedcmObserver.dispose();
    await webmcpObserver.dispose();
    diagObserver.dispose();
    for (const rebound of reboundTransports) {
      try {
        rebound.close();
      } catch {
        // Already closed.
      }
    }
    const result = {
      ok: !failure,
      failure,
      planArtifact,
      journalArtifact,
      elapsedMs: Date.now() - started,
      requestedSteps: plan.steps.length,
      completedSteps: results.filter(r => r.status === 'complete').length,
      failedOptionalSteps,
      steps: results,
      ...(fedcmPrompts.length ? { fedcmPrompts } : {}),
      ...(webmcpTools.length ? { webmcpTools } : {}),
      ...(capturedDownloads.length ? { downloads: capturedDownloads } : {}),
      ...(downloadedFilesOf(capturedDownloads, cdp.outputDir).length
        ? {
            downloadedFiles: downloadedFilesOf(
              capturedDownloads,
              cdp.outputDir
            ),
          }
        : {}),
      ...(harReplaySummary ? { harReplay: harReplaySummary } : {}),
      coverage: {
        executedSteps: results.length,
        unvisitedSteps: plan.steps.length - results.length,
        boundary:
          'selected targets and frames during this plan; no site-wide coverage',
      },
      eventCoverage: eventCoverage(streams),
    };
    cdp.saveArtifact('browser-result.json', result);
    if (
      webmcpTools.length > 0 &&
      !plan.steps.some(
        (s: { op?: string }) => s.op === 'webmcp' || s.op === 'snapshot'
      )
    ) {
      process.stdout.write(
        `${formatWebMcpLine(webmcpTools, '[NOTE] WebMCP tools on page')}\n`
      );
    }
    for (const skipped of failedOptionalSteps)
      console.log(
        `[FINDING] BROWSER_OPTIONAL_FAILED ${JSON.stringify(skipped)}`
      );
    if (failure) {
      process.exitCode = 1;
      console.log(`[FINDING] BROWSER_STOPPED ${JSON.stringify(failure)}`);
    } else
      console.log(
        `[METRIC] BROWSER completed=${result.completedSteps}/${result.requestedSteps} failedOptional=${failedOptionalSteps.length} elapsedMs=${result.elapsedMs}`
      );
  }
  return { ok: !failure, results };
}
