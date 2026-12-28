/**
 * Network events: an observation window that records WebSocket, Server-Sent Events and HTTP
 * request/response events into network-events.jsonl (one event per line). Payloads are saved
 * whole in sidecar files payloads/<n>.txt|.bin that the event line names. Credential headers
 * (Authorization, Cookie, Set-Cookie, Proxy-Authorization) are redacted in the jsonl and stdout;
 * payload sidecars are raw evidence and may contain tokens.
 */
import { appendFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Handler, Payload, Session } from '../cdp-connection.mjs';
import type { CdpEventParams } from '../cdp-types.mjs';
import { observeTargetEvents } from '../target-events.mjs';
import { out } from './evidence-io.mjs';
import {
  captureBound,
  captureGaps,
  captureSetup,
  noGaps,
  printCaptureGaps,
  runStart,
  windowSettled,
} from './live-har-wait.mjs';
import {
  cookieRows,
  headerCookieRows,
  mergeHeaders,
  redactHeaders,
} from './net-headers.mjs';

const env = process.env;
const KINDS = ['websocket', 'sse', 'http'] as const;
type Kind = (typeof KINDS)[number];
/** Event lines printed inline; the jsonl keeps every line and `query` pages the rest. */
const PAGE_ROWS = 10;

const invalid = (error: string) => {
  out(`[FINDING] NETWORK_EVENTS_INVALID ${JSON.stringify({ error })}`);
  process.exitCode = 2;
};

function parseKinds(): Kind[] | string {
  if (!env.NETEVENTS_KINDS) return [...KINDS];
  let parsed: unknown;
  try {
    parsed = JSON.parse(env.NETEVENTS_KINDS);
  } catch {
    return 'NETEVENTS_KINDS must be a JSON array';
  }
  if (
    !Array.isArray(parsed) ||
    !parsed.length ||
    !parsed.every(k => KINDS.includes(k))
  )
    return `NETEVENTS_KINDS must be a non-empty array of ${KINDS.join('|')}`;
  return parsed as Kind[];
}

/** The run's bound beyond the window (NETEVENTS_TIMEOUT_MS): the runner's work on a tab it opened shares it. */
export const bound = () => captureBound('NETEVENTS_TIMEOUT_MS');

export async function run(cdp: Session) {
  const ms = Number(env.NETEVENTS_MS);
  if (!env.NETEVENTS_MS || !Number.isSafeInteger(ms) || ms < 1)
    return invalid('NETEVENTS_MS is required and must be a positive integer');
  const kinds = parseKinds();
  if (typeof kinds === 'string') return invalid(kinds);
  const match = env.NETEVENTS_MATCH ?? '';
  let boundMs: number;
  try {
    boundMs = bound();
  } catch (error) {
    return invalid((error as Error).message);
  }

  const file = join(cdp.outputDir, 'network-events.jsonl');
  const payloadDir = join(cdp.outputDir, 'payloads');
  writeFileSync(file, '', { mode: 0o600 });
  const started = Date.now();
  // Chrome's answers beyond the window (setup, worker audits, cleanup) wait no later than this.
  // Counted from the run's start: the runner's work on a tab it opened is within it too.
  const deadline = runStart(cdp) + ms + boundMs;
  const setup = captureSetup(cdp, deadline);
  const counts: Record<string, number> = { websocket: 0, sse: 0, http: 0 };
  const rows: Payload[] = [];
  let n = 0;
  let unmatched = 0;
  let unresolvedUrlEvents = 0;
  let hasPayloads = false;
  const urls = new Map<string, string>();
  const frameIds = new Map<string, string>();
  const listeners = new Map<string, Handler>();
  type NetworkEvent = Payload & {
    requestKey: string;
    sessionId: string | null;
  };
  const on = <E extends keyof CdpEventParams>(
    event: E,
    handler: (
      event: CdpEventParams[E] & {
        requestKey: string;
        sessionId: string | null;
      }
    ) => void
  ) => {
    const listener: Handler = (
      payload: Payload,
      meta: { sessionId?: string } = {}
    ) => {
      const sessionId = meta.sessionId ?? null;
      const requestKey = JSON.stringify([sessionId, payload.requestId]);
      if (typeof payload.frameId === 'string' && payload.frameId)
        frameIds.set(requestKey, payload.frameId);
      handler({
        ...(payload as CdpEventParams[E]),
        requestKey,
        sessionId,
      });
    };
    listeners.set(event, listener);
    cdp.on(event, listener);
  };

  const wanted = (kind: Kind, url: string | undefined) => {
    if (!kinds.includes(kind)) return false;
    if (match && !(url ?? '').includes(match)) {
      unmatched++;
      return false;
    }
    return true;
  };
  const record = (
    kind: Kind,
    type: string,
    event: NetworkEvent,
    fields: Payload,
    payload?: { data: Buffer; ext: 'txt' | 'bin' }
  ) => {
    const index = n++;
    const row: Payload = {
      n: index,
      t: Date.now() - started,
      kind,
      type,
      requestId: event.requestId,
      sessionId: event.sessionId,
      frameId: frameIds.get(event.requestKey) ?? null,
      url: urls.get(event.requestKey),
      ...fields,
    };
    if (payload) {
      mkdirSync(payloadDir, { recursive: true, mode: 0o700 });
      const name = `payloads/${index}.${payload.ext}`;
      writeFileSync(join(cdp.outputDir, name), payload.data, { mode: 0o600 });
      row.payloadFile = name;
      row.payloadBytes = payload.data.length;
      hasPayloads = true;
    }
    counts[kind]++;
    if (rows.length < PAGE_ROWS) rows.push(row);
    appendFileSync(file, `${JSON.stringify(row)}\n`);
  };
  const text = (value: string) => ({
    data: Buffer.from(value, 'utf8'),
    ext: 'txt' as const,
  });

  on('Network.webSocketCreated', p => {
    urls.set(p.requestKey, p.url);
    if (wanted('websocket', p.url))
      record('websocket', 'created', p, {
        initiator: p.initiator?.type,
      });
  });
  on('Network.webSocketWillSendHandshakeRequest', p => {
    if (wanted('websocket', urls.get(p.requestKey)))
      record('websocket', 'handshakeRequest', p, {
        headers: redactHeaders(p.request?.headers),
      });
  });
  on('Network.webSocketHandshakeResponseReceived', p => {
    if (wanted('websocket', urls.get(p.requestKey)))
      record('websocket', 'handshakeResponse', p, {
        status: p.response?.status,
        headers: redactHeaders(p.response?.headers),
      });
  });
  for (const [event, direction] of [
    ['webSocketFrameSent', 'sent'],
    ['webSocketFrameReceived', 'received'],
  ] as const)
    on(`Network.${event}`, p => {
      if (!wanted('websocket', urls.get(p.requestKey))) return;
      const binary = p.response.opcode !== 1;
      record(
        'websocket',
        `frame-${direction}`,
        p,
        { direction, opcode: p.response.opcode },
        binary
          ? { data: Buffer.from(p.response.payloadData, 'base64'), ext: 'bin' }
          : text(p.response.payloadData)
      );
    });
  on('Network.webSocketFrameError', p => {
    if (wanted('websocket', urls.get(p.requestKey)))
      record('websocket', 'frame-error', p, {
        errorMessage: p.errorMessage,
      });
  });
  on('Network.webSocketClosed', p => {
    if (wanted('websocket', urls.get(p.requestKey)))
      record('websocket', 'closed', p, {});
  });

  on('Network.eventSourceMessageReceived', p => {
    if (wanted('sse', urls.get(p.requestKey)))
      record(
        'sse',
        'message',
        p,
        { eventName: p.eventName, eventId: p.eventId },
        text(p.data ?? '')
      );
  });

  on('Network.requestWillBeSent', p => {
    urls.set(p.requestKey, p.request.url);
    if (wanted('http', p.request.url))
      record('http', 'request', p, {
        method: p.request.method,
        resourceType: p.type,
        headers: redactHeaders(p.request.headers),
        hasPostData: Boolean(p.request.hasPostData),
        initiator: p.initiator,
        redirectFrom: p.redirectResponse?.url,
        timestamp: p.timestamp,
        wallTime: p.wallTime,
      });
  });
  on('Network.requestWillBeSentExtraInfo', p => {
    // Extra-info can precede the request or follow a later redirect. requestId
    // alone does not identify its URL; retain it for identity-based research.
    if (kinds.includes('http')) {
      unresolvedUrlEvents++;
      record('http', 'request-extra', p, {
        url: null,
        urlAssociation: 'unresolved-redirect-hop',
        ...(match ? { urlFilter: 'unresolved' } : {}),
        headers: redactHeaders(p.headers),
        // Cookie names and why one was withheld; never a value.
        cookies: p.associatedCookies
          ? cookieRows('request', p.associatedCookies)
          : headerCookieRows('request', mergeHeaders(p.headers)),
      });
    }
  });
  on('Network.responseReceived', p => {
    urls.set(p.requestKey, p.response.url);
    if (wanted('http', p.response.url))
      record('http', 'response', p, {
        status: p.response.status,
        mimeType: p.response.mimeType,
        protocol: p.response.protocol,
        fromDiskCache: p.response.fromDiskCache,
        headers: redactHeaders(p.response.headers),
        timing: p.response.timing,
        timestamp: p.timestamp,
      });
  });
  on('Network.responseReceivedExtraInfo', p => {
    if (kinds.includes('http')) {
      unresolvedUrlEvents++;
      record('http', 'response-extra', p, {
        url: null,
        urlAssociation: 'unresolved-redirect-hop',
        ...(match ? { urlFilter: 'unresolved' } : {}),
        status: p.statusCode,
        headers: redactHeaders(p.headers),
        cookies: [
          ...headerCookieRows('response', mergeHeaders(p.headers)),
          ...cookieRows('response', p.blockedCookies),
        ],
      });
    }
  });
  on('Network.loadingFinished', p => {
    if (wanted('http', urls.get(p.requestKey)))
      record('http', 'finished', p, {
        encodedDataLength: p.encodedDataLength,
        timestamp: p.timestamp,
      });
  });
  on('Network.loadingFailed', p => {
    if (wanted('http', urls.get(p.requestKey)))
      record('http', 'failed', p, {
        errorText: p.errorText,
        canceled: p.canceled,
        blockedReason: p.blockedReason,
        timestamp: p.timestamp,
      });
  });

  // Every listener precedes domain activation and child attachment, both of which may replay events.
  let targetEvents: Awaited<ReturnType<typeof observeTargetEvents>> | undefined;
  let observationCompleted = false;
  let sources = noGaps();
  try {
    // A setup call unanswered at the bound spends it: the rest is not sent and the window skipped.
    await setup.send('Network.enable');
    if (!setup.spent()) {
      targetEvents = await observeTargetEvents(
        cdp,
        ['Network'],
        undefined,
        setup.bound
      );
      setup.observe(targetEvents);
    }
    if (env.NETEVENTS_URL) {
      await setup.send('Page.enable');
      const nav = await setup.send<{ errorText?: string }>('Page.navigate', {
        url: env.NETEVENTS_URL,
      });
      // A closed connection is named once, by CAPTURE_CONNECTION_CLOSED.
      const errorText = nav
        ? nav.errorText
        : setup.closed()
          ? undefined
          : "Page.navigate was not answered or not sent within the capture's bound (NETEVENTS_MS + NETEVENTS_TIMEOUT_MS from the run's start); see unanswered";
      if (errorText)
        out(
          `[FINDING] NETWORK_EVENTS_NAVIGATION_FAILED ${JSON.stringify({ errorText })}`
        );
    }
    if (!setup.spent()) {
      setup.begin('window');
      await new Promise(resolve => setTimeout(resolve, ms));
      observationCompleted = true;
    }
  } finally {
    setup.begin('stop');
    // Shared workers are checked against their own resource timing while still attached.
    if (targetEvents) {
      sources = await captureGaps(targetEvents, sessionId =>
        [...urls]
          .filter(([key]) => JSON.parse(key)[0] === sessionId)
          .map(([, url]) => url)
      );
      await targetEvents.stop();
    }
    // Read as the reply is written: every row up to now, the observation's included.
    const gaps = setup.gaps(sources);
    for (const [event, listener] of listeners) cdp.off(event, listener);
    const coverageFile = join(cdp.outputDir, 'network-events-coverage.json');
    writeFileSync(
      coverageFile,
      `${JSON.stringify(
        {
          observationCompleted,
          // The window ran in full on an open connection, every related source was observed and
          // setup was answered.
          settled: windowSettled(observationCompleted, gaps),
          windowMs: ms,
          boundMs,
          observedEvents: n,
          unresolvedUrlEvents,
          kinds,
          match,
          targetEvents: targetEvents?.coverage() ?? null,
          ...gaps,
          existingSocketsNotReplayed: true,
          workersRequireProtocolRelationship: true,
        },
        null,
        2
      )}\n`,
      { mode: 0o600 }
    );
    out(`[ARTIFACT] NETWORK_EVENTS_COVERAGE ${coverageFile}`);
    printCaptureGaps(gaps, out);
  }

  const total = n;
  if (unresolvedUrlEvents)
    out(
      `[NOTE] NETWORK_EXTRA_INFO_UNASSOCIATED count=${unresolvedUrlEvents}; URL/hop unavailable, retained by sessionId and requestId${match ? ' despite unresolved URL filter' : ''}`
    );
  out(
    `[METRIC] NETWORK_EVENTS windowMs=${ms} total=${total} websocket=${counts.websocket} sse=${counts.sse} http=${counts.http} filteredOut=${unmatched} kinds=${kinds.join(',')}${match ? ` match=${JSON.stringify(match)}` : ''}`
  );
  for (const row of rows.slice(0, PAGE_ROWS))
    out(
      `[EVENT] ${JSON.stringify({ n: row.n, t: row.t, kind: row.kind, type: row.type, url: row.url, status: row.status, direction: row.direction, payloadFile: row.payloadFile, payloadBytes: row.payloadBytes })}`
    );
  if (total > PAGE_ROWS) {
    out(
      `[EVENT] ${PAGE_ROWS} of ${total} events shown; every line is in the jsonl`
    );
    out(
      `[NEXT] ${JSON.stringify({
        command: process.execPath,
        args: [
          join(
            dirname(fileURLToPath(import.meta.url)),
            '..',
            'evidence-query.mjs'
          ),
          '--file',
          file,
          '--format',
          'jsonl',
          '--cursor',
          String(PAGE_ROWS),
          '--limit',
          String(PAGE_ROWS),
        ],
      })}`
    );
  }
  out(`[ARTIFACT] NETWORK_EVENTS ${file}`);
  if (hasPayloads)
    out(
      `[ARTIFACT] NETWORK_EVENTS_PAYLOADS ${payloadDir} (raw frame and message payloads; may contain tokens, treat like HAR bodies)`
    );
}
