import { writeFileSync, appendFileSync } from 'fs';
import { join } from 'path';
import type { Session } from '../cdp-connection.mjs';
import type { RunnerSession } from '../cdp-runner-session.mjs';
import { capturedFailure, closedAt, errorMessage } from '../error-message.mjs';
import type {
  SharedWorkerGap,
  UnansweredCall,
  UnobservedSource,
} from '../target-events.mjs';
import {
  observeTargetEvents,
  passed,
  spender,
  spending,
} from '../target-events.mjs';
import { beforeWindow, entryTime } from './capture-window.mjs';
import { captureSubscriptions } from './capture-subscriptions.mjs';
import type {
  ExtraInfo,
  MonitorEvent,
  NetworkRecord,
} from './live-har-format.mjs';
import {
  type CaptureClosed,
  type CaptureSetup,
  captureBound,
  captureGaps,
  captureSetup,
  printCaptureGaps,
  printFindings,
  runStart,
  waitWindow,
} from './live-har-wait.mjs';
import { mainDocument } from './navigation-outcome.mjs';
import {
  cookieRows,
  headerCookieRows,
  mergeHeaders,
  redactHeaders,
} from './net-headers.mjs';
import type { NavigationOutcome } from './navigation-outcome.mjs';
import { createSourceMapResolver } from '../sourcemap-resolver.mjs';
import {
  LONG_TASK_OBSERVER_JS,
  collectPerformanceSnapshot,
  harDocument,
  isAnsweredElsewhere,
  isInFlight,
  isPending,
  redactBodyText,
  safeUrl,
  summarize,
} from './live-har-format.mjs';
import { requestSessions } from './request-sessions.mjs';

const oneLine = (text: string) => text.replace(/\s+/g, ' ').trim();

export type HarMonitorConfig = {
  monitorMs: number;
  slowMs: number;
  maxStdoutItems: number;
  monitorUrl: string;
  maxRecords: number;
  maxEvents: number;
  maxBodyBytes: number;
};

function envInt(
  env: NodeJS.ProcessEnv,
  name: string,
  fallback: number,
  min = 0
): number {
  const raw = env[name]?.trim();
  if (!raw) return fallback;
  const parsed = Number.parseInt(raw, 10);
  return Number.isSafeInteger(parsed) && parsed >= min ? parsed : fallback;
}

/** Reads live-HAR monitor limits dynamically per monitor start rather than at module import time. */
export function readHarMonitorConfig(
  env: NodeJS.ProcessEnv = process.env
): HarMonitorConfig {
  return {
    monitorMs: envInt(env, 'MONITOR_MS', 30000, 0),
    slowMs: envInt(env, 'SLOW_MS', 1000, 0),
    maxStdoutItems: envInt(env, 'MAX_STDOUT_ITEMS', 10, 0),
    monitorUrl: env.MONITOR_URL || '',
    maxRecords: envInt(env, 'OCTO_HAR_MAX_RECORDS', 5000, 1),
    maxEvents: envInt(env, 'OCTO_HAR_MAX_EVENTS', 10000, 1),
    maxBodyBytes: envInt(env, 'OCTO_HAR_MAX_BODY_BYTES', 16384, 0),
  };
}

/** The runner adds its run-folder helpers; a bare session runs the monitor without them. */
type MonitorSession = Session &
  Partial<Pick<RunnerSession, 'upsertResourceMap' | 'writeSessionMetadata'>>;

/**
 * Prints and records page exceptions and console errors/warnings with `loggedAt`, the time Chrome
 * stamped. An entry stamped before `startedAt` (replayed from an earlier load when the domain was
 * enabled) is recorded with `beforeWindow: true` and not printed as this window's.
 */
function watchPageErrors(
  on: Session['on'],
  pushEvent: (event: MonitorEvent) => void,
  startedAt: number
) {
  const when = (params: unknown) => {
    const at = entryTime(params);
    return {
      ...(at === undefined ? {} : { loggedAt: new Date(at).toISOString() }),
      ...(beforeWindow(startedAt, params) ? { beforeWindow: true } : {}),
    };
  };
  on('Runtime.exceptionThrown', (params, meta = {}) => {
    const { exceptionDetails } = params;
    const message =
      exceptionDetails.exception?.description ?? exceptionDetails.text;
    const frame = exceptionDetails.stackTrace?.callFrames?.[0];
    const stamp = when(params);
    if (!stamp.beforeWindow) {
      console.log(`[EXCEPTION] ${message.split('\n')[0]}`);
      if (frame)
        console.log(
          `[EXCEPTION_LOCATION] ${frame.url}:${frame.lineNumber}:${frame.columnNumber}`
        );
    }
    pushEvent({
      kind: 'exception',
      sessionId: meta.sessionId ?? null,
      message,
      frame,
      stack: exceptionDetails.stackTrace?.callFrames,
      ...stamp,
    });
  });

  // Browser-side messages: failed resource loads, CSP and deprecation reports.
  on('Log.entryAdded', (params, meta = {}) => {
    const { entry } = params;
    if (!['error', 'warning'].includes(entry.level)) return;
    const stamp = when(params);
    if (!stamp.beforeWindow)
      console.log(`[LOG:${entry.level.toUpperCase()}] ${entry.text}`);
    pushEvent({
      kind: 'log',
      sessionId: meta.sessionId ?? null,
      type: entry.level,
      source: entry.source,
      message: entry.text,
      url: entry.url,
      stack: entry.stackTrace?.callFrames,
      ...stamp,
    });
  });

  on('Runtime.consoleAPICalled', (params, meta = {}) => {
    const { type, args, stackTrace } = params;
    if (!['error', 'warning'].includes(type)) return;
    const stamp = when(params);
    const message = args
      .map((a: { value?: unknown; description?: string }) =>
        a.value !== undefined
          ? typeof a.value === 'string'
            ? a.value
            : JSON.stringify(a.value)
          : (a.description ?? '[object]')
      )
      .join(' ');
    if (!stamp.beforeWindow)
      console.log(`[CONSOLE:${type.toUpperCase()}] ${message}`);
    pushEvent({
      kind: 'console',
      sessionId: meta.sessionId ?? null,
      type,
      message,
      stack: stackTrace?.callFrames,
      ...stamp,
    });
  });
}

/** Records every request on `records` and reports failures and slow responses. */
function watchNetwork(
  cdp: Session,
  on: Session['on'],
  records: Map<string, NetworkRecord>,
  pushEvent: (event: MonitorEvent) => void,
  bodyReads: Promise<unknown>[],
  cfg: HarMonitorConfig
) {
  const sessions = requestSessions();
  let hop = 0;
  let slowPrinted = 0;
  // Cookie headers and cookie verdicts arrive in extra-info events, before or after the main event.
  // The network stack names a request by its browser-wide id and reports extra info to the session
  // of the frame that started it, which need not be the session that announced the request (a
  // worker's fetch), so extra info is kept per request id.
  const extras = new Map<string, ExtraInfo>();
  const extrasOf = (requestId: string) => {
    let found = extras.get(requestId);
    if (!found) extras.set(requestId, (found = { request: [], response: [] }));
    return found;
  };
  on(
    'Network.requestWillBeSentExtraInfo',
    ({ requestId, headers, associatedCookies }, meta = {}) => {
      extrasOf(requestId).request.push({
        headers,
        associatedCookies,
      });
      pushEvent({
        kind: 'request-extra',
        requestId,
        sessionId: meta.sessionId ?? null,
        ordinal: extrasOf(requestId).request.length - 1,
        headers: redactHeaders(headers),
        cookies: associatedCookies
          ? cookieRows('request', associatedCookies)
          : headerCookieRows('request', mergeHeaders(headers)),
      });
    }
  );
  on(
    'Network.responseReceivedExtraInfo',
    ({ requestId, headers, statusCode, blockedCookies }, meta = {}) => {
      extrasOf(requestId).response.push({
        headers,
        statusCode,
        blockedCookies,
      });
      pushEvent({
        kind: 'response-extra',
        requestId,
        sessionId: meta.sessionId ?? null,
        ordinal: extrasOf(requestId).response.length - 1,
        statusCode,
        headers: redactHeaders(headers),
        cookies: [
          ...headerCookieRows('response', mergeHeaders(headers)),
          ...cookieRows('response', blockedCookies),
        ],
      });
    }
  );
  on(
    'Network.requestWillBeSent',
    (
      {
        requestId,
        loaderId,
        request,
        wallTime,
        timestamp,
        initiator,
        type,
        frameId,
        redirectResponse,
        redirectHasExtraInfo,
      },
      meta: { sessionId?: string } = {}
    ) => {
      const key = sessions.announce(requestId, meta.sessionId);
      const prior = records.get(key);
      let extraInfoCandidateIndex: number | null = 0;
      if (prior && redirectResponse) {
        prior.hasExtraInfo = redirectHasExtraInfo;
        prior.extraInfoIndex = redirectHasExtraInfo
          ? (prior.extraInfoCandidateIndex ?? null)
          : null;
        extraInfoCandidateIndex =
          typeof redirectHasExtraInfo === 'boolean' &&
          prior.extraInfoCandidateIndex != null
            ? prior.extraInfoCandidateIndex + Number(redirectHasExtraInfo)
            : null;
        prior.response = redirectResponse;
        prior.end = Date.now();
        prior.complete = true;
        if (records.size < cfg.maxRecords) {
          records.set(`${key}:redirect:${hop++}`, prior);
        }
      }
      if (!records.has(key) && records.size >= cfg.maxRecords) {
        return;
      }
      records.set(key, {
        extras: extrasOf(requestId),
        extraInfoIndex: null,
        extraInfoCandidateIndex,
        hop: prior && redirectResponse ? (prior.hop ?? 0) + 1 : 0,
        requestId,
        loaderId,
        frameId,
        sessionId: meta.sessionId ?? null,
        complete: false,
        request,
        method: request.method,
        url: request.url,
        start: Date.now(),
        startWallTime: wallTime ? wallTime * 1000 : Date.now(),
        timestamp,
        initiator,
        type,
      });
    }
  );

  on(
    'Network.responseReceived',
    ({ requestId, response, type, hasExtraInfo }, meta = {}) => {
      const record = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (!record) return;
      record.response = response;
      record.responseSessionId = meta.sessionId ?? null;
      record.hasExtraInfo = hasExtraInfo;
      record.extraInfoIndex = hasExtraInfo
        ? (record.extraInfoCandidateIndex ?? null)
        : null;
      record.type = type ?? record.type;
      record.end = Date.now();
      const ms = record.end - record.start;
      if (response.status >= 400) {
        console.log(
          `[NETWORK_ERROR] ${response.status} ${record.method} ${safeUrl(record.url)} ${ms}ms`
        );
      } else if (ms >= cfg.slowMs && slowPrinted++ < cfg.maxStdoutItems) {
        console.log(
          `[METRIC] slow-request status=${response.status} method=${record.method} ms=${ms} url=${safeUrl(record.url)}`
        );
      }
      pushEvent({
        kind: 'response',
        requestId,
        sessionId: record.sessionId,
        status: response.status,
        method: record.method,
        url: safeUrl(record.url),
        ms,
        type: record.type,
      });
    }
  );

  on(
    'Network.loadingFinished',
    ({ requestId, encodedDataLength }, meta = {}) => {
      const record = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (!record) return;
      record.complete = true;
      record.encodedDataLength = encodedDataLength;
      record.end = Date.now();
      const status = record.response?.status ?? 0;
      const mime = record.response?.mimeType ?? '';
      if (
        cfg.maxBodyBytes > 0 &&
        status >= 400 &&
        (encodedDataLength ?? 0) <= cfg.maxBodyBytes &&
        (!mime || /json|text|xml|javascript/i.test(mime))
      ) {
        // The body is held by the session that finished loading it.
        bodyReads.push(
          cdp
            .send('Network.getResponseBody', { requestId }, meta.sessionId)
            .then(res => {
              if (typeof res?.body !== 'string' || !res.body) return;
              const decoded = res.base64Encoded
                ? Buffer.from(res.body, 'base64').toString('utf8')
                : res.body;
              if (Buffer.byteLength(decoded, 'utf8') <= cfg.maxBodyBytes) {
                record.responseBody = redactBodyText(decoded, mime);
              }
            })
            .catch(() => {})
        );
      }
    }
  );

  on(
    'Network.loadingFailed',
    (
      { requestId, errorText, blockedReason },
      meta: { sessionId?: string } = {}
    ) => {
      const key = sessions.keyOf(requestId, meta.sessionId);
      const record: NetworkRecord = records.get(key) ?? {
        requestId,
        start: Date.now(),
        url: 'unknown',
        method: 'GET',
      };
      record.complete = true;
      record.failed = true;
      record.errorText = errorText;
      record.blockedReason = blockedReason;
      record.end = Date.now();
      records.set(key, record);
      console.log(
        `[NETWORK_FAILED] ${safeUrl(record.url)} ${blockedReason ? `blocked=${blockedReason}` : errorText}`
      );
      pushEvent({
        kind: 'network-failed',
        requestId,
        sessionId: meta.sessionId || null,
        url: safeUrl(record.url),
        errorText,
        blockedReason,
      });
    }
  );
}

type SourceMaps = Awaited<ReturnType<typeof createSourceMapResolver>>;

/** Resolve each exception frame through `maps`; true when any frame was mapped. */
function mapExceptions(events: MonitorEvent[], maps: SourceMaps) {
  let enriched = false;
  for (const ev of events) {
    if (ev.kind !== 'exception') continue;
    const f = ev.frame as
      | { scriptId?: string; lineNumber?: number; columnNumber?: number }
      | undefined;
    if (typeof f?.scriptId !== 'string' || typeof f?.lineNumber !== 'number')
      continue;
    const orig = maps.resolve(f.scriptId, f.lineNumber, f.columnNumber ?? 0);
    if (orig?.source) {
      ev.sourceMapped = {
        source: orig.source,
        line: orig.line,
        column: orig.col,
        ...(orig.name ? { name: orig.name } : {}),
      };
      enriched = true;
    }
  }
  return enriched;
}

/** Why the summary has no `target`: setup stopped short, so the page was never read. */
const TARGET_NOT_READ =
  'not read: setup stopped short (see unanswered), so the page was neither loaded by this capture nor read for its URL, title or timing';
const TARGET_CLOSED =
  'not read: the connection closed (see connectionClosed), so the page was not read for its URL, title or timing';
/** Why the summary has no `target`: the bound ended its read (see unanswered). */
const targetUnread = (error: unknown) =>
  `not read: ${errorMessage(error)}, so the page was not read for its URL, title or timing`;

/** The run's bound beyond the window (MONITOR_TIMEOUT_MS): the runner's work on a tab it opened shares it. */
export const bound = () => captureBound('MONITOR_TIMEOUT_MS');

export async function run(
  cdp: MonitorSession,
  options: {
    onReady?: () => Promise<void>;
    monitorMs?: number;
    url?: string;
    /** End the window early once the page loaded, or loaded and kept no request in flight for idleMs. */
    waitUntil?: 'load' | 'networkIdle';
    idleMs?: number;
    /**
     * The caller's bound (epoch ms) when its check began before this monitor: setup, the window
     * and every wait for an answer stop there. Without it, a waitUntil capture is bound by
     * monitorMs, and a fixed window with no action by monitorMs plus `boundMs`.
     */
    deadline?: number;
    /**
     * The bound in ms on Chrome's answers beyond a fixed window with no action (setup before it;
     * bodies, worker audits, source maps and cleanup after it); default env MONITOR_TIMEOUT_MS,
     * else CAPTURE_BOUND_MS. An action (`onReady`) of unknown length bounds its own steps.
     */
    boundMs?: number;
    /**
     * The caller's setup, when calls it made before this monitor share its bound. The caller's
     * capture goes on after this monitor returns, so the verdicts it completes later (`settled`,
     * the unanswered calls and their count) are the caller's to print, read from this setup as it
     * writes its reply; this monitor prints each other gap it holds.
     */
    setup?: CaptureSetup;
    /**
     * The caller's reads of the page (dev-check's screenshot, URL and title): core evidence, run
     * right after this monitor's own page read and before any optional work (the exception
     * source-map pass and its cleanup), so a stuck optional call cannot cost them.
     */
    readPage?: () => Promise<void>;
    /**
     * The caller's source-map resolver, listening since before this monitor (dev-check's):
     * exception frames resolve through it, and it is told where the navigated document begins.
     * Without it, the monitor resolves exception frames with a resolver of its own after the window.
     */
    maps?: SourceMaps;
  } = {}
) {
  const cfg = readHarMonitorConfig();
  const {
    onReady,
    monitorMs = cfg.monitorMs,
    url = cfg.monitorUrl,
    waitUntil,
    idleMs = 500,
  } = options;
  if (![monitorMs, idleMs].every(ms => Number.isSafeInteger(ms) && ms >= 0))
    throw new Error('Invalid monitorMs or idleMs');
  const captureStartedAt = Date.now();
  // With a wait condition, monitorMs bounds the whole capture: no wait for an answer runs past it.
  // A fixed window with no action (the standalone recipe) knows its length up front: window + bound.
  const boundMs =
    options.deadline !== undefined || waitUntil || onReady
      ? undefined
      : (options.boundMs ?? bound());
  // A fixed window's bound counts from the run's start: the runner's work on a tab it opened is
  // within it too.
  const deadline =
    options.deadline ??
    (waitUntil
      ? captureStartedAt + monitorMs
      : boundMs === undefined
        ? undefined
        : runStart(cdp) + monitorMs + boundMs);
  // The window ends at monitorMs, or earlier at the caller's bound.
  const windowMs =
    deadline === undefined
      ? monitorMs
      : Math.max(0, Math.min(monitorMs, deadline - captureStartedAt));
  // Each setup call waits for its answer no later than the bound; one unanswered there spends it.
  // Every other call (bodies, source maps, the page read, cleanup) goes through its session.
  const setup = options.setup ?? captureSetup(cdp, deadline);
  let actionError: string | null = null;

  const records = new Map<string, NetworkRecord>();
  const events: MonitorEvent[] = [];
  const eventsPath = join(cdp.outputDir, 'events.ndjson');
  writeFileSync(eventsPath, '', { mode: 0o600, flag: 'wx' });
  console.log(`[ARTIFACT] EVENTS ${eventsPath}`);
  const pushEvent = (event: MonitorEvent) => {
    if (events.length >= cfg.maxEvents) return;
    const safeEvent = { at: new Date().toISOString(), ...event };
    events.push(safeEvent);
    appendFileSync(eventsPath, `${JSON.stringify(safeEvent)}\n`);
  };

  const subscriptions = captureSubscriptions(cdp);
  let targetEvents: Awaited<ReturnType<typeof observeTargetEvents>> | undefined;
  const bodyReads: Promise<unknown>[] = [];
  let loaded = !url;
  const onLoad = () => {
    loaded = true;
  };
  let navigatedFrame: string | undefined;
  let navigationError: string | null = null;
  const count = (state: (record: NetworkRecord) => boolean) =>
    [...records.values()].filter(state).length;
  const pending = () => count(isPending);
  let settled = false;
  let unobserved: UnobservedSource[] = [];
  let sharedWorkersNotCaptured: SharedWorkerGap[] = [];
  /** Script URLs whose source maps had not loaded when the exception pass reached the bound. */
  let unresolvedSourceMaps: string[] = [];
  let sourceMapError: string | null = null;
  let progress: ReturnType<typeof setInterval> | undefined;
  try {
    watchNetwork(
      setup.session('bodies'),
      subscriptions.on,
      records,
      pushEvent,
      bodyReads,
      cfg
    );
    watchPageErrors(subscriptions.on, pushEvent, captureStartedAt);
    subscriptions.on('Page.loadEventFired', onLoad);
    await setup.send('Runtime.enable');
    await setup.send('Network.enable');
    await setup.send('Log.enable');
    await setup.send('Page.enable');
    await setup.send('Runtime.evaluate', { expression: LONG_TASK_OBSERVER_JS });
    if (!setup.spent()) {
      targetEvents = await observeTargetEvents(
        cdp,
        ['Network', 'Runtime', 'Log'],
        undefined,
        setup.bound
      );
      setup.observe(targetEvents);
    }
    if (url) {
      // Scripts parsed before this point belong to the document the tab held before.
      options.maps?.documentStarts();
      const navigated = await setup.send<{
        frameId?: string;
        errorText?: string;
      }>('Page.navigate', { url: url });
      navigatedFrame = navigated?.frameId;
      navigationError = navigated
        ? (navigated.errorText ?? null)
        : setup.closed()
          ? 'Page.navigate was not answered: the connection closed; see connectionClosed'
          : "Page.navigate was not answered or not sent within the capture's bound; see unanswered";
    }
    if (onReady) {
      try {
        await onReady();
      } catch (error) {
        actionError = errorMessage(error);
        process.exitCode = 1;
        console.log(`[FINDING] MONITORED_ACTION_ERROR ${actionError}`);
      }
    }
    progress = setInterval(
      () =>
        console.log(
          `[PROGRESS] NETWORK observed=${records.size} inFlight=${count(isInFlight)} pending=${pending()} targets=${targetEvents?.coverage().targets.length ?? 0}`
        ),
      1000
    );
    // A related target or shared worker still being set up may have requests the capture cannot
    // see yet: not idle.
    // Setup spent the bound: no window is left to watch.
    if (!setup.spent()) setup.begin('window');
    // The window is the wait in progress: the deadline passing during it is spent by it, also for
    // a row made (a paused target released) before the window looks at the clock again.
    const windowWait = `the window${waitUntil ? ` (waitUntil=${waitUntil} not met)` : ''}`;
    const met =
      !setup.spent() &&
      (await spending(setup.bound, windowWait, () =>
        waitWindow(
          {
            waitUntil,
            monitorMs: windowMs,
            idleMs,
            startedAt: captureStartedAt,
          },
          () => loaded,
          () => count(isInFlight) + (targetEvents?.settling() ?? 0)
        )
      ));
    if (!met && passed(setup.bound)) setup.bound.spentBy ??= windowWait;
    const atClose = targetEvents?.unobserved() ?? [];
    if (bodyReads.length)
      await setup.wait(
        'response bodies still loading',
        Promise.allSettled(bodyReads)
      );
    if (targetEvents) {
      // A shared worker runs while the capture attaches: its own resource timing names what it
      // loaded before Network was on in its session.
      const gaps = await captureGaps(targetEvents, sessionId =>
        [...records.values()]
          .filter(record => record.sessionId === sessionId)
          .map(record => record.url)
      );
      sharedWorkersNotCaptured = gaps.sharedWorkersNotCaptured;
      // A source unobserved when the window closed stays named, beside what the audit found.
      const sources = new Map(
        atClose.map(row => [row.targetId, { ...row, url: safeUrl(row.url) }])
      );
      for (const row of gaps.unobserved) sources.set(row.targetId, row);
      unobserved = [...sources.values()];
    }
    // Settled only when the condition held, every related source was observed throughout and
    // the capture's setup was answered.
    settled = met && !unobserved.length && !setup.unanswered().length;
  } finally {
    setup.begin('stop');
    clearInterval(progress);
    try {
      await targetEvents?.stop();
    } finally {
      subscriptions.dispose();
    }
  }
  // The window ends when the listeners go: what the monitor watched, not the ceiling it was given.
  const monitoredMs = Date.now() - captureStartedAt;
  // The core evidence first: the page read (and the caller's), before any optional work, so a
  // stuck optional call (a source map, its Debugger.disable) costs only its own row.
  // Setup stopped short: the page was not loaded by this capture, so it is not read either.
  let targetNotRead = setup.closed()
    ? TARGET_CLOSED
    : setup.stopped()
      ? TARGET_NOT_READ
      : undefined;
  let performanceSnapshot: Awaited<
    ReturnType<typeof collectPerformanceSnapshot>
  > = { resources: [], longTasks: [] };
  if (!targetNotRead)
    try {
      performanceSnapshot = await collectPerformanceSnapshot(setup.session());
    } catch (error) {
      // The bound ended the read, or the connection closed: the session named it; else an error.
      if (!capturedFailure(error)) throw error;
      targetNotRead = setup.closed() ? TARGET_CLOSED : targetUnread(error);
    }
  const pageRead = !targetNotRead;
  await options.readPage?.();
  // Exception frames are mapped after cleanup and the page reads, so a map that never loads cannot
  // spend the bound they need. Source maps load until the bound; without one, until each answered.
  const hasMappedCandidates = events.some(e => {
    const f = e.frame as { scriptId?: string; lineNumber?: number } | undefined;
    return (
      e.kind === 'exception' &&
      typeof f?.scriptId === 'string' &&
      typeof f?.lineNumber === 'number'
    );
  });
  if (hasMappedCandidates) {
    const own = !options.maps;
    try {
      if (own && setup.closed())
        throw new Error('not run: the connection closed');
      if (own && passed(setup.bound))
        throw new Error(
          `not run: the capture's bound was spent before Debugger.enable by ${spender(setup.bound) ?? 'the steps before it'}`
        );
      const maps =
        options.maps ??
        (await createSourceMapResolver(setup.session('sourceMaps'), {
          deadline,
        }));
      await setup.wait('source maps still loading', maps.loads());
      unresolvedSourceMaps = maps.loading().map(safeUrl);
      if (mapExceptions(events, maps))
        writeFileSync(
          eventsPath,
          `${events.map(ev => JSON.stringify(ev)).join('\n')}\n`,
          { mode: 0o600 }
        );
      // Its failure is the session's to name (a row or the closure).
      if (own)
        await setup
          .session('sourceMaps')
          .send('Debugger.disable', {}, undefined, { cleanup: true })
          .catch(() => {});
    } catch (error) {
      // Exception events stay unmapped; the reply says why (a closure is named once, elsewhere).
      sourceMapError =
        closedAt(error) === undefined
          ? errorMessage(error)
          : 'not run: the connection closed (see connectionClosed)';
    }
  }
  const unanswered = pending();
  const answeredElsewhere = count(isAnsweredElsewhere);
  // The connection closed (seen by any call up to here): what was captured is kept, and nothing
  // more is sent. Calls named after cleanup (source maps, the page read) join the rows.
  const connectionClosed = setup.closed();
  if (connectionClosed) settled = false;
  // Setup and cleanup calls still unanswered at the bound, named once each, as of this summary.
  const unansweredCalls = setup.unanswered();
  const resourceEntries = performanceSnapshot.resources ?? [];
  const summary: ReturnType<typeof summarize> & {
    actualMonitorMs?: number;
    boundMs?: number;
    actionError?: unknown;
    targetEvents?: unknown;
    sharedWorkersNotCaptured?: typeof sharedWorkersNotCaptured;
    unobserved?: UnobservedSource[];
    unanswered?: UnansweredCall[];
    sourceMaps?: { unresolved: string[]; error?: string };
    targetNotRead?: string;
    connectionClosed?: CaptureClosed;
  } = summarize(records, {
    events,
    resourceEntries,
    performanceSnapshot,
    slowMs: cfg.slowMs,
    monitorMs,
  });
  if (targetNotRead) summary.targetNotRead = targetNotRead;
  summary.actualMonitorMs = monitoredMs;
  if (boundMs !== undefined) summary.boundMs = boundMs;
  summary.actionError = actionError;
  summary.targetEvents = targetEvents?.coverage() ?? null;
  summary.sharedWorkersNotCaptured = sharedWorkersNotCaptured;
  summary.unobserved = unobserved;
  summary.unanswered = unansweredCalls;
  if (connectionClosed) summary.connectionClosed = connectionClosed;
  const sourceMaps =
    unresolvedSourceMaps.length || sourceMapError
      ? {
          unresolved: unresolvedSourceMaps,
          ...(sourceMapError ? { error: sourceMapError } : {}),
        }
      : undefined;
  if (sourceMaps) summary.sourceMaps = sourceMaps;
  const har = harDocument(records, {
    performanceSnapshot,
    monitorMs,
    title: pageRead
      ? (performanceSnapshot.title ?? cdp.targetInfo.title ?? '')
      : '',
  });

  const harPath = join(cdp.outputDir, 'live-network.har');
  const summaryPath = join(cdp.outputDir, 'network-summary.json');
  const resourcesPath = join(cdp.outputDir, 'resource-timing.json');

  writeFileSync(harPath, `${JSON.stringify(har, null, 2)}\n`, { mode: 0o600 });
  writeFileSync(summaryPath, `${JSON.stringify(summary, null, 2)}\n`, {
    mode: 0o600,
  });
  writeFileSync(
    resourcesPath,
    `${JSON.stringify(resourceEntries, null, 2)}\n`,
    { mode: 0o600 }
  );

  cdp.upsertResourceMap?.('live-har-monitor', {
    type: 'browser-monitor-artifacts',
    harPath,
    eventsPath,
    summaryPath,
    resourcesPath,
    targetUrl: cdp.targetInfo.url,
  });
  cdp.writeSessionMetadata?.({
    lastHarPath: harPath,
    lastNetworkSummaryPath: summaryPath,
  });

  // A caller's capture goes on after this monitor: settled and the unanswered calls it completes
  // later (a paused target released meanwhile is one) are its to print, once (one reply, one count).
  const ownsReport = !options.setup;
  console.log(
    `[METRIC] live-monitor target="${url || cdp.targetInfo.url}" monitoredMs=${monitoredMs} limitMs=${monitorMs}${waitUntil ? ` waitUntil=${waitUntil}${ownsReport ? ` settled=${settled}` : ''}` : ''} pending=${unanswered}${answeredElsewhere ? ` answeredElsewhere=${answeredElsewhere}` : ''}${sharedWorkersNotCaptured.length ? ` sharedWorkersNotCaptured=${sharedWorkersNotCaptured.length}` : ''}${unobserved.length ? ` unobserved=${unobserved.length}` : ''}${ownsReport && unansweredCalls.length ? ` unanswered=${unansweredCalls.length}` : ''}`
  );

  // Each shared worker whose requests are not all in this capture, and each related source the
  // window could not observe throughout (settled is not claimed), named in full.
  printCaptureGaps({
    sharedWorkersNotCaptured,
    unobserved,
    unanswered: ownsReport ? unansweredCalls : [],
    ...(connectionClosed ? { connectionClosed } : {}),
  });
  // A caller's resolver (dev-check's) is the caller's to report: one line per gap.
  if (sourceMaps && !options.maps)
    console.log(
      `[FINDING] SOURCEMAP_UNRESOLVED count=${sourceMaps.unresolved.length}${sourceMaps.error ? ` error=${oneLine(sourceMaps.error)}` : ''} reason=the exception source-map pass ended before these maps loaded; their exception frames keep generated positions${sourceMaps.unresolved.length ? ` scripts=${sourceMaps.unresolved.join(' ')}` : ''}`
    );
  console.log(
    `[METRIC] requests=${summary.counts.requests} failed=${summary.counts.failed} slow=${summary.counts.slow} exceptions=${summary.counts.exceptions} consoleErrors=${summary.counts.consoleErrors} beforeWindow=${summary.counts.beforeWindow} longTasks=${summary.counts.longTasks}`
  );
  printFindings(summary, cfg.maxStdoutItems);
  for (const failure of summary.failures.slice(0, 3)) {
    const bodyNote =
      typeof failure.responseBody === 'string' && failure.responseBody
        ? ` body=${failure.responseBody.replace(/\s+/g, ' ').slice(0, 240)}`
        : '';
    console.log(
      `[FINDING] HTTP_ERROR status=${failure.status} method=${failure.method} url=${failure.url}${bodyNote}`
    );
  }
  const inWindow = events.filter(e => !e.beforeWindow);
  for (const ev of inWindow
    .filter(e => e.kind === 'console' && e.type === 'error')
    .slice(0, 3)) {
    const msg = typeof ev.message === 'string' ? ev.message : '';
    console.log(
      `[FINDING] CONSOLE_ERROR ${msg.replace(/\s+/g, ' ').slice(0, 220)}`
    );
  }
  for (const ev of inWindow.filter(e => e.kind === 'exception').slice(0, 3)) {
    const msg = typeof ev.message === 'string' ? ev.message : '';
    const firstLine = msg.split('\n')[0].slice(0, 200);
    const mapped = ev.sourceMapped as
      | { source?: string; line?: number; column?: number; name?: string }
      | undefined;
    const rawFrame = ev.frame as
      { url?: string; lineNumber?: number; columnNumber?: number } | undefined;
    const origin = mapped?.source
      ? ` sourceMapped=${mapped.source}:${mapped.line}:${mapped.column}${mapped.name ? ` (${mapped.name})` : ''}`
      : rawFrame?.url
        ? ` location=${safeUrl(rawFrame.url)}:${(rawFrame.lineNumber ?? 0) + 1}:${(rawFrame.columnNumber ?? 0) + 1}`
        : '';
    console.log(`[FINDING] UNCAUGHT_EXCEPTION ${firstLine}${origin}`);
  }
  console.log(`[ARTIFACT] HAR ${harPath}`);
  console.log(`[ARTIFACT] EVENTS ${eventsPath}`);
  console.log(`[ARTIFACT] SUMMARY ${summaryPath}`);
  console.log(`[ARTIFACT] RESOURCE_TIMING ${resourcesPath}`);
  const navigation: NavigationOutcome | null = url
    ? {
        error: navigationError,
        document: mainDocument(records.values(), navigatedFrame),
      }
    : null;
  return {
    summary,
    events,
    navigation,
    loaded,
    settled,
    pending: unanswered,
    answeredElsewhere,
    sharedWorkersNotCaptured,
    unobserved,
    unanswered: unansweredCalls,
    connectionClosed,
    sourceMaps,
    harPath,
    eventsPath,
    summaryPath,
    resourcesPath,
  };
}
