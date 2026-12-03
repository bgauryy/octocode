import { writeFileSync, appendFileSync } from 'fs';
import { join } from 'path';
import type { Session } from '../cdp-connection.mjs';
import type { RunnerSession } from '../cdp-runner-session.mjs';
import { errorMessage } from '../error-message.mjs';
import { observeTargetEvents } from '../target-events.mjs';
import { captureSubscriptions } from './capture-subscriptions.mjs';
import type {
  ExtraInfo,
  MonitorEvent,
  NetworkRecord,
} from './live-har-format.mjs';
import { printFindings, waitWindow } from './live-har-wait.mjs';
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
  redactBodyText,
  safeUrl,
  summarize,
} from './live-har-format.mjs';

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

/** Prints and records page exceptions and console errors/warnings. */
function watchPageErrors(
  on: Session['on'],
  pushEvent: (event: MonitorEvent) => void
) {
  on('Runtime.exceptionThrown', ({ exceptionDetails }, meta = {}) => {
    const message =
      exceptionDetails.exception?.description ?? exceptionDetails.text;
    const frame = exceptionDetails.stackTrace?.callFrames?.[0];
    console.log(`[EXCEPTION] ${message.split('\n')[0]}`);
    if (frame)
      console.log(
        `[EXCEPTION_LOCATION] ${frame.url}:${frame.lineNumber}:${frame.columnNumber}`
      );
    pushEvent({
      kind: 'exception',
      sessionId: meta.sessionId ?? null,
      message,
      frame,
      stack: exceptionDetails.stackTrace?.callFrames,
    });
  });

  // Browser-side messages: failed resource loads, CSP and deprecation reports.
  on('Log.entryAdded', ({ entry }, meta = {}) => {
    if (!['error', 'warning'].includes(entry.level)) return;
    console.log(`[LOG:${entry.level.toUpperCase()}] ${entry.text}`);
    pushEvent({
      kind: 'log',
      sessionId: meta.sessionId ?? null,
      type: entry.level,
      source: entry.source,
      message: entry.text,
      url: entry.url,
      stack: entry.stackTrace?.callFrames,
    });
  });

  on('Runtime.consoleAPICalled', ({ type, args, stackTrace }, meta = {}) => {
    if (!['error', 'warning'].includes(type)) return;
    const message = args
      .map((a: { value?: unknown; description?: string }) =>
        a.value !== undefined
          ? typeof a.value === 'string'
            ? a.value
            : JSON.stringify(a.value)
          : (a.description ?? '[object]')
      )
      .join(' ');
    console.log(`[CONSOLE:${type.toUpperCase()}] ${message}`);
    pushEvent({
      kind: 'console',
      sessionId: meta.sessionId ?? null,
      type,
      message,
      stack: stackTrace?.callFrames,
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
  const requestKey = (requestId: string, meta: { sessionId?: string }) =>
    JSON.stringify([meta.sessionId || null, requestId]);
  let hop = 0;
  let slowPrinted = 0;
  // Cookie headers and cookie verdicts arrive in extra-info events, before or after the main event.
  const extras = new Map<string, ExtraInfo>();
  const extrasOf = (key: string) => {
    let found = extras.get(key);
    if (!found) extras.set(key, (found = { request: [], response: [] }));
    return found;
  };
  on(
    'Network.requestWillBeSentExtraInfo',
    ({ requestId, headers, associatedCookies }, meta = {}) => {
      extrasOf(requestKey(requestId, meta)).request.push({
        headers,
        associatedCookies,
      });
      pushEvent({
        kind: 'request-extra',
        requestId,
        sessionId: meta.sessionId ?? null,
        ordinal: extrasOf(requestKey(requestId, meta)).request.length - 1,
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
      extrasOf(requestKey(requestId, meta)).response.push({
        headers,
        statusCode,
        blockedCookies,
      });
      pushEvent({
        kind: 'response-extra',
        requestId,
        sessionId: meta.sessionId ?? null,
        ordinal: extrasOf(requestKey(requestId, meta)).response.length - 1,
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
      const prior = records.get(requestKey(requestId, meta));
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
          records.set(
            `${requestKey(requestId, meta)}:redirect:${hop++}`,
            prior
          );
        }
      }
      if (
        !records.has(requestKey(requestId, meta)) &&
        records.size >= cfg.maxRecords
      ) {
        return;
      }
      records.set(requestKey(requestId, meta), {
        extras: extrasOf(requestKey(requestId, meta)),
        extraInfoIndex: null,
        extraInfoCandidateIndex,
        hop: prior && redirectResponse ? (prior.hop ?? 0) + 1 : 0,
        requestId,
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
      const record = records.get(requestKey(requestId, meta));
      if (!record) return;
      record.response = response;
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
      const record = records.get(requestKey(requestId, meta));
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
        bodyReads.push(
          cdp
            .send(
              'Network.getResponseBody',
              { requestId },
              record.sessionId || undefined
            )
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
      const record: NetworkRecord = records.get(
        requestKey(requestId, meta)
      ) ?? {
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
      records.set(requestKey(requestId, meta), record);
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

export async function run(
  cdp: MonitorSession,
  options: {
    onReady?: () => Promise<void>;
    monitorMs?: number;
    url?: string;
    /** End the window early once the page loaded, or loaded and kept no request pending for idleMs. */
    waitUntil?: 'load' | 'networkIdle';
    idleMs?: number;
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
  const pending = () => [...records.values()].filter(r => !r.complete).length;
  let settled = false;
  let progress: ReturnType<typeof setInterval> | undefined;
  try {
    watchNetwork(cdp, subscriptions.on, records, pushEvent, bodyReads, cfg);
    watchPageErrors(subscriptions.on, pushEvent);
    subscriptions.on('Page.loadEventFired', onLoad);
    await cdp.send('Runtime.enable');
    await cdp.send('Network.enable');
    await cdp.send('Log.enable');
    await cdp.send('Page.enable');
    await cdp.send('Runtime.evaluate', { expression: LONG_TASK_OBSERVER_JS });
    targetEvents = await observeTargetEvents(cdp, [
      'Network',
      'Runtime',
      'Log',
    ]);
    if (url) {
      const navigated = await cdp.send('Page.navigate', { url: url });
      navigatedFrame = navigated?.frameId;
      navigationError = navigated?.errorText ?? null;
    }
    console.log(
      `[METRIC] live-monitor target="${url || cdp.targetInfo.url}" durationMs=${monitorMs}`
    );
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
          `[PROGRESS] NETWORK observed=${records.size} pending=${[...records.values()].filter(r => !r.complete).length} targets=${targetEvents?.coverage().targets.length ?? 0}`
        ),
      1000
    );
    settled = await waitWindow(
      { waitUntil, monitorMs, idleMs, startedAt: captureStartedAt },
      () => loaded,
      pending
    );
    if (bodyReads.length) await Promise.allSettled(bodyReads);
    const hasMappedCandidates = events.some(e => {
      const f = e.frame as
        { scriptId?: string; lineNumber?: number } | undefined;
      return (
        e.kind === 'exception' &&
        typeof f?.scriptId === 'string' &&
        typeof f?.lineNumber === 'number'
      );
    });
    if (hasMappedCandidates) {
      try {
        const maps = await createSourceMapResolver(cdp);
        await maps.settle(400);
        let enriched = false;
        for (const ev of events) {
          if (ev.kind !== 'exception') continue;
          const f = ev.frame as
            | { scriptId?: string; lineNumber?: number; columnNumber?: number }
            | undefined;
          if (
            typeof f?.scriptId === 'string' &&
            typeof f?.lineNumber === 'number'
          ) {
            const orig = maps.resolve(
              f.scriptId,
              f.lineNumber,
              f.columnNumber ?? 0
            );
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
        }
        if (enriched) {
          writeFileSync(
            eventsPath,
            `${events.map(ev => JSON.stringify(ev)).join('\n')}\n`,
            { mode: 0o600 }
          );
        }
        await cdp.send('Debugger.disable').catch(() => {});
      } catch {
        // Keep unmapped exception events if source-map resolution is unavailable.
      }
    }
  } finally {
    clearInterval(progress);
    try {
      await targetEvents?.stop();
    } finally {
      subscriptions.dispose();
    }
  }
  const performanceSnapshot = await collectPerformanceSnapshot(cdp);
  const resourceEntries = performanceSnapshot.resources ?? [];
  const summary: ReturnType<typeof summarize> & {
    actualMonitorMs?: number;
    actionError?: unknown;
    targetEvents?: unknown;
  } = summarize(records, {
    events,
    resourceEntries,
    performanceSnapshot,
    slowMs: cfg.slowMs,
    monitorMs,
  });
  summary.actualMonitorMs = Date.now() - captureStartedAt;
  summary.actionError = actionError;
  summary.targetEvents = targetEvents.coverage();
  const har = harDocument(records, {
    performanceSnapshot,
    monitorMs,
    title: performanceSnapshot.title ?? cdp.targetInfo.title ?? '',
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

  console.log(
    `[METRIC] requests=${summary.counts.requests} failed=${summary.counts.failed} slow=${summary.counts.slow} exceptions=${summary.counts.exceptions} consoleErrors=${summary.counts.consoleErrors} longTasks=${summary.counts.longTasks}`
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
  for (const ev of events
    .filter(e => e.kind === 'console' && e.type === 'error')
    .slice(0, 3)) {
    const msg = typeof ev.message === 'string' ? ev.message : '';
    console.log(
      `[FINDING] CONSOLE_ERROR ${msg.replace(/\s+/g, ' ').slice(0, 220)}`
    );
  }
  for (const ev of events.filter(e => e.kind === 'exception').slice(0, 3)) {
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
    pending: pending(),
    harPath,
    eventsPath,
    summaryPath,
    resourcesPath,
  };
}
