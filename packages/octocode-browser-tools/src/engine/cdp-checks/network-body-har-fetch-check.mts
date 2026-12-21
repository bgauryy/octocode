import { writeFileSync } from 'fs';
import { join } from 'path';
import type { Session } from '../cdp-connection.mjs';
import { capturedFailure, closedAt, errorMessage } from '../error-message.mjs';
import { observeTargetEvents, within } from '../target-events.mjs';
import {
  captureBound,
  captureGaps,
  captureSetup,
  noGaps,
  printCaptureGaps,
  runStart,
  windowSettled,
} from './live-har-wait.mjs';
import { captureSubscriptions } from './capture-subscriptions.mjs';
import { requestSessions } from './request-sessions.mjs';

/** One request seen through CDP Network events. */
type BodyRecord = {
  requestId: string;
  frameId?: string;
  sessionId?: string;
  url: string;
  method: string;
  type?: string;
  start: number;
  end?: number;
  complete: boolean;
  status?: number;
  statusText?: string;
  mimeType?: string;
  protocol?: string;
  headersReceived?: number;
  errorText?: string;
};

/** A response body read with Network.getResponseBody, or the reason it could not be read. */
type CapturedBody = {
  requestId: string;
  sessionId?: string;
  url: string;
  status?: number;
  mimeType?: string;
  base64Encoded?: boolean;
  body?: string;
  error?: string;
};

const API_URL = 'https://example.test/api/data';
const BODY = JSON.stringify({ ok: true, items: [{ id: 1, name: 'alpha' }] });
// Live: BODY_URL=<page> loads a real page; BODY_MATCH=<substring> picks responses
// (default: XHR/Fetch or JSON). No BODY_URL runs the hermetic fixture.
const LIVE_URL = process.env.BODY_URL || '';
const MATCH = process.env.BODY_MATCH || '';
const WAIT_MS = Math.max(
  500,
  Math.min(30000, Number.parseInt(process.env.BODY_WAIT_MS ?? '3000', 10))
);
const wanted = (record: BodyRecord) =>
  MATCH
    ? record.url.includes(MATCH)
    : LIVE_URL
      ? record.type === 'XHR' ||
        record.type === 'Fetch' ||
        /json/i.test(record.mimeType || '')
      : record.url.includes('/api/data');

function harEntry(record: BodyRecord, captured: Partial<CapturedBody>) {
  const bodyText = captured.body || '';
  const size = Buffer.byteLength(
    bodyText,
    captured.base64Encoded ? 'base64' : 'utf8'
  );
  return {
    startedDateTime: new Date(record.start).toISOString(),
    time: Math.max(0, (record.end || Date.now()) - record.start),
    request: {
      method: record.method,
      url: record.url,
      httpVersion: record.protocol || '',
      cookies: [],
      headers: [],
      queryString: [],
      headersSize: -1,
      bodySize: 0,
    },
    response: {
      status: record.status || 0,
      statusText: record.statusText || '',
      httpVersion: record.protocol || '',
      cookies: [],
      headers: [],
      content: {
        size,
        ...(captured.base64Encoded ? { encoding: 'base64' } : {}),
        mimeType: record.mimeType || 'application/json',
        text: bodyText,
      },
      redirectURL: '',
      headersSize: -1,
      bodySize: size,
    },
    cache: {},
    timings: {
      blocked: -1,
      dns: -1,
      connect: -1,
      send: 0,
      wait: Math.max(0, (record.end || Date.now()) - record.start),
      receive: 0,
      ssl: -1,
    },
    _requestId: record.requestId,
    _frameId: record.frameId,
    _sessionId: record.sessionId,
    _pending: !record.complete,
    _bodyError: captured.error || null,
    _errorText: record.errorText || null,
    _timingsEstimated: true,
  };
}

/**
 * The hermetic fixture: answers the fixture API request and lets every other request through. A
 * reply the capture's session ended (its bound, or the closed connection) is not an error of its
 * own: the capture names it.
 */
function fulfillFixture(cdp: Session, on: Session['on']) {
  on('Fetch.requestPaused', ({ requestId, request }) =>
    (request.url.includes('/api/data')
      ? cdp.send('Fetch.fulfillRequest', {
          requestId,
          responseCode: 200,
          responsePhrase: 'OK',
          responseHeaders: [
            { name: 'content-type', value: 'application/json' },
            { name: 'access-control-allow-origin', value: '*' },
          ],
          body: Buffer.from(BODY).toString('base64'),
        })
      : cdp.send('Fetch.continueRequest', { requestId })
    ).catch((error: unknown) => {
      if (!capturedFailure(error)) throw error;
    })
  );
}

/** The run's bound beyond the window (BODY_TIMEOUT_MS): the runner's work on a tab it opened shares it. */
export const bound = () => captureBound('BODY_TIMEOUT_MS');

export async function run(cdp: Session) {
  const waitMs = LIVE_URL ? WAIT_MS : 1500;
  // Chrome's answers beyond the window (setup, bodies, worker audits, cleanup) wait no later than this.
  const boundMs = bound();
  // Counted from the run's start: the runner's work on a tab it opened is within it too.
  const deadline = runStart(cdp) + waitMs + boundMs;
  // A setup call unanswered at the bound spends it: the rest is not sent and the window skipped.
  const setup = captureSetup(cdp, deadline);
  let ran = false;
  /** Records whose body read is still unanswered. */
  const reading = new Set<BodyRecord>();
  const records = new Map<string, BodyRecord>();
  const sessions = requestSessions();
  const redirects: BodyRecord[] = [];
  // CDP reuses requestId across redirect hops. The record object identifies
  // one hop, including same-URL redirects; a request continued on another
  // session (a worker's script) stays on its announcing session's record.
  const bodies = new Map<BodyRecord, CapturedBody>();
  const pending: Promise<void>[] = [];
  const subscriptions = captureSubscriptions(cdp);
  const on = subscriptions.on;
  let targetEvents: Awaited<ReturnType<typeof observeTargetEvents>> | undefined;
  let sources = noGaps();
  try {
    if (!LIVE_URL) fulfillFixture(setup.session('fixture'), on);
    on(
      'Network.requestWillBeSent',
      (
        { requestId, request, type, frameId, redirectResponse },
        meta: { sessionId?: string } = {}
      ) => {
        const key = sessions.announce(requestId, meta.sessionId);
        const prior = records.get(key);
        if (prior && redirectResponse) {
          prior.status = redirectResponse.status;
          prior.end = Date.now();
          prior.complete = true;
          redirects.push(prior);
        }
        records.set(key, {
          requestId,
          frameId,
          sessionId: meta.sessionId,
          url: request.url,
          method: request.method,
          type,
          start: Date.now(),
          complete: false,
        });
      }
    );
    on('Network.responseReceived', ({ requestId, response }, meta = {}) => {
      const record = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (!record) return;
      record.status = response.status;
      record.statusText = response.statusText;
      record.mimeType = response.mimeType;
      record.protocol = response.protocol;
      record.headersReceived = Date.now();
    });
    // Bodies are complete only after loadingFinished.
    on('Network.loadingFinished', ({ requestId }, meta = {}) => {
      const record = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (record) {
        record.end = Date.now();
        record.complete = true;
      }
      if (!record?.status || !wanted(record)) return;
      // The body is held by the session that finished loading it.
      const bodySession = meta.sessionId;
      reading.add(record);
      pending.push(
        setup
          .session('bodies')
          .send('Network.getResponseBody', { requestId }, bodySession)
          .then(body => {
            bodies.set(record, {
              requestId,
              sessionId: bodySession,
              url: record.url,
              status: record.status,
              mimeType: record.mimeType,
              base64Encoded: body.base64Encoded,
              body: body.body,
            });
            console.log(
              `[NETWORK_BODY] ${record.status} ${record.url} chars=${body.body.length}`
            );
          })
          .catch((error: unknown) => {
            // A body the closed connection could not read says so on its entry; the closure
            // itself is named once, by the capture's session.
            const closed = closedAt(error) !== undefined;
            const message = closed
              ? 'the connection closed before its body was read'
              : errorMessage(error);
            bodies.set(record, {
              requestId,
              sessionId: bodySession,
              url: record.url,
              error: message,
            });
            // A read the bound ended is named by the capture's session (see unanswered).
            if (!capturedFailure(error))
              console.log(`[NETWORK_BODY_ERROR] ${record.url} ${message}`);
          })
          .finally(() => reading.delete(record))
      );
    });

    on('Network.loadingFailed', ({ requestId, errorText }, meta = {}) => {
      const record = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (record) {
        record.end = Date.now();
        record.complete = true;
        record.errorText = errorText;
      }
    });
    await setup.send('Runtime.enable');
    await setup.send('Network.enable');
    await setup.send('Page.enable');
    if (!LIVE_URL)
      await setup.send('Fetch.enable', {
        patterns: [
          { urlPattern: '*example.test/api/data*', requestStage: 'Request' },
        ],
      });
    if (!setup.spent()) {
      targetEvents = await observeTargetEvents(
        cdp,
        ['Network'],
        undefined,
        setup.bound
      );
      setup.observe(targetEvents);
    }
    const html = `<script>fetch('${API_URL}').then(r=>r.json()).then(j=>document.body.textContent=JSON.stringify(j)).catch(e=>document.body.textContent=e.message)</script>`;
    const navigation = await setup.send<{ errorText?: string }>(
      'Page.navigate',
      { url: LIVE_URL || `data:text/html,${encodeURIComponent(html)}` }
    );
    if (navigation?.errorText)
      console.log(
        `[FINDING] NETWORK_BODY_NAVIGATION_FAILED ${JSON.stringify({ errorText: navigation.errorText })}`
      );
    if (!setup.spent()) {
      setup.begin('window');
      await new Promise(r => setTimeout(r, waitMs));
      ran = true;
    }
  } finally {
    setup.begin('stop');
    try {
      // Shared workers are checked against their own resource timing while still attached.
      if (targetEvents) {
        sources = await captureGaps(targetEvents, sessionId =>
          [...redirects, ...records.values()]
            .filter(record => record.sessionId === sessionId)
            .map(record => record.url)
        );
        await targetEvents.stop();
      }
    } finally {
      subscriptions.dispose();
      // A body still unread at the bound is named on its entry, not waited for.
      await within(deadline, Promise.allSettled(pending));
      for (const record of reading)
        bodies.set(record, {
          requestId: record.requestId,
          sessionId: record.sessionId,
          url: record.url,
          error:
            'Network.getResponseBody had no answer when the capture reached its bound',
        });
    }
  }
  // Read as the reply is written (after the wait for bodies): every row up to now, the
  // observation's included.
  const gaps = setup.gaps(sources);
  const entries = [...redirects, ...records.values()].map(r =>
    harEntry(r, bodies.get(r) || {})
  );
  const har = {
    coverage: {
      boundMs,
      // The window ran in full on an open connection, every related source was observed and
      // setup was answered.
      settled: windowSettled(ran, gaps),
      targetEvents: targetEvents?.coverage() ?? null,
      pending: entries.filter(e => e._pending).length,
      ...gaps,
    },
    log: {
      version: '1.2',
      creator: { name: 'octocode-browser-tools', version: '1' },
      entries,
    },
  };
  const harPath = join(cdp.outputDir, 'network-body.har');
  const bodiesPath = join(cdp.outputDir, 'network-bodies.json');
  writeFileSync(harPath, `${JSON.stringify(har, null, 2)}\n`, { mode: 0o600 });
  writeFileSync(
    bodiesPath,
    `${JSON.stringify([...bodies.values()], null, 2)}\n`,
    {
      mode: 0o600,
    }
  );
  console.log(
    `[METRIC] HAR entries=${entries.length} bodies=${bodies.size}${gaps.sharedWorkersNotCaptured.length ? ` sharedWorkersNotCaptured=${gaps.sharedWorkersNotCaptured.length}` : ''}${gaps.unobserved.length ? ` unobserved=${gaps.unobserved.length}` : ''}${gaps.unanswered.length ? ` unanswered=${gaps.unanswered.length}` : ''}`
  );
  printCaptureGaps(gaps);
  console.log(`[ARTIFACT] HAR ${harPath}`);
  console.log(`[ARTIFACT] NETWORK_BODIES ${bodiesPath}`);
}
