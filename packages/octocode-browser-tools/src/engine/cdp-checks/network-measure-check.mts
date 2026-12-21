/**
 * Network measure: classify requests, failures, slow calls, by resource type.
 * Hermetic: Fetch-mocks an API + navigates a fixture. Live: MEASURE_URL or MEASURE_EXISTING=1.
 */
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Session } from '../cdp-connection.mjs';
import { capturedFailure } from '../error-message.mjs';
import { observeTargetEvents } from '../target-events.mjs';
import {
  captureBound,
  captureGaps,
  captureSetup,
  noGaps,
  printCaptureGaps,
  runStart,
  windowSettled,
} from './live-har-wait.mjs';
import { requestSessions } from './request-sessions.mjs';

/** One request (or redirect hop) seen through CDP Network events. */
type RequestRecord = {
  requestId: string;
  hop: number;
  url: string;
  method: string;
  type?: string;
  kind?: string;
  initiator?: string | null;
  frameId?: string;
  sessionId?: string | null;
  start: number;
  timestamp?: number;
  complete?: boolean;
  end?: number;
  ms?: number;
  status?: number;
  mimeType?: string;
  headersMs?: number;
  encodedDataLength?: number;
  redirectURL?: string;
  failed?: boolean;
  errorText?: string;
  blockedReason?: string;
};

const SLOW_MS = Number(process.env.NET_SLOW_MS || 1000);
const API_URL = 'https://example.test/api/measure';
const API_BODY = JSON.stringify({ ok: true, id: 'net-measure' });
const FIXTURE = `data:text/html,${encodeURIComponent(`<!doctype html><script>
fetch('${API_URL}').then(r=>r.json()).then(j=>{document.title='ok';document.body.textContent=JSON.stringify(j)}).catch(e=>{document.body.textContent=e.message});
fetch('https://example.test/missing').catch(()=>{});
</script><body>network-measure</body>`)}`;

function classify(url: string) {
  try {
    const u = new URL(url);
    const path = u.pathname.toLowerCase();
    if (/\.(js|mjs)(\?|$)/.test(path)) return 'script';
    if (/\.(css)(\?|$)/.test(path)) return 'stylesheet';
    if (/\.(png|jpe?g|gif|webp|svg|ico)(\?|$)/.test(path)) return 'image';
    if (/\.(woff2?|ttf|otf)(\?|$)/.test(path)) return 'font';
    if (u.protocol === 'data:') return 'data';
    if (path.includes('/api/') || u.search.includes('graphql')) return 'api';
    return 'other';
  } catch {
    return 'other';
  }
}

/**
 * The hermetic fixture: a JSON API answer, a 404, and every other request passed through. A reply
 * the capture's session ended (its bound, or the closed connection) is not an error of its own:
 * the capture names it.
 */
function fulfillFixture(cdp: Session) {
  cdp.on('Fetch.requestPaused', ({ requestId, request }) =>
    answerFixture(cdp, requestId, request.url).catch((error: unknown) => {
      if (!capturedFailure(error)) throw error;
    })
  );
}

async function answerFixture(cdp: Session, requestId: string, url: string) {
  const fulfill = (
    responseCode: number,
    phrase: string,
    type: string,
    body: string
  ) =>
    cdp.send('Fetch.fulfillRequest', {
      requestId,
      responseCode,
      responsePhrase: phrase,
      responseHeaders: [
        { name: 'content-type', value: type },
        { name: 'access-control-allow-origin', value: '*' },
      ],
      body: Buffer.from(body).toString('base64'),
    });
  if (url.includes('/api/measure'))
    await fulfill(200, 'OK', 'application/json', API_BODY);
  else if (url.includes('/missing'))
    await fulfill(404, 'Not Found', 'text/plain', 'missing');
  else await cdp.send('Fetch.continueRequest', { requestId });
}

/** The run's bound beyond the window (NET_TIMEOUT_MS): the runner's work on a tab it opened shares it. */
export const bound = () => captureBound('NET_TIMEOUT_MS');

export async function run(cdp: Session) {
  const existing = process.env.MEASURE_EXISTING === '1';
  const measureUrl = process.env.MEASURE_URL || null;
  const useFixture = !existing && !measureUrl;
  const navUrl = measureUrl || (useFixture ? FIXTURE : null);
  const waitMs = Number(process.env.NET_WAIT_MS || (navUrl ? 1500 : 2000));
  // Chrome's answers beyond the window (setup, worker audits, cleanup) wait no later than this.
  const boundMs = bound();
  // Counted from the run's start: the runner's work on a tab it opened is within it too.
  const deadline = runStart(cdp) + waitMs + boundMs;
  // A setup call unanswered at the bound spends it: the rest is not sent and the window skipped.
  const setup = captureSetup(cdp, deadline);

  await setup.send('Runtime.enable');
  await setup.send('Network.enable');
  await setup.send('Page.enable');
  await setup.send('Log.enable');

  if (useFixture) {
    await setup.send('Fetch.enable', {
      patterns: [
        { urlPattern: '*example.test/api/measure*', requestStage: 'Request' },
        { urlPattern: '*example.test/missing*', requestStage: 'Request' },
      ],
    });
    fulfillFixture(setup.session('fixture'));
  }

  const records = new Map<string, RequestRecord>();
  const sessions = requestSessions();
  const history: RequestRecord[] = [];
  const startedAt = Date.now();
  const finish = (rec: RequestRecord, timestamp: number | undefined) => {
    rec.end = Date.now();
    rec.ms = Math.max(
      0,
      timestamp != null && rec.timestamp != null
        ? Math.round((timestamp - rec.timestamp) * 1000)
        : rec.end - rec.start
    );
    rec.complete = true;
  };
  cdp.on(
    'Network.requestWillBeSent',
    (
      {
        requestId,
        request,
        type,
        initiator,
        timestamp,
        redirectResponse,
        frameId,
      },
      meta: { sessionId?: string } = {}
    ) => {
      const key = sessions.announce(requestId, meta.sessionId);
      const prior = records.get(key);
      if (prior && redirectResponse) {
        prior.status = redirectResponse.status;
        prior.redirectURL = request.url;
        finish(prior, timestamp);
        history.push(prior);
      }
      records.set(key, {
        requestId,
        hop: prior ? prior.hop + 1 : 0,
        url: request.url,
        method: request.method,
        type: type || 'Other',
        kind: classify(request.url),
        initiator: initiator?.type || null,
        frameId,
        sessionId: meta.sessionId || null,
        start: Date.now(),
        timestamp,
        complete: false,
      });
    }
  );
  cdp.on(
    'Network.responseReceived',
    ({ requestId, response, type, timestamp }, meta = {}) => {
      const rec = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (!rec) return;
      rec.status = response.status;
      rec.mimeType = response.mimeType;
      rec.type = type || rec.type;
      rec.headersMs =
        timestamp != null && rec.timestamp != null
          ? Math.round((timestamp - rec.timestamp) * 1000)
          : Date.now() - rec.start;
    }
  );
  cdp.on(
    'Network.loadingFinished',
    ({ requestId, timestamp, encodedDataLength }, meta = {}) => {
      const rec = records.get(sessions.keyOf(requestId, meta.sessionId));
      if (rec) {
        finish(rec, timestamp);
        rec.encodedDataLength = encodedDataLength;
      }
    }
  );
  cdp.on(
    'Network.loadingFailed',
    ({ requestId, errorText, blockedReason, timestamp }, meta = {}) => {
      const key = sessions.keyOf(requestId, meta.sessionId);
      const rec: RequestRecord = records.get(key) || {
        requestId,
        hop: 0,
        url: 'unknown',
        method: 'unknown',
        start: Date.now(),
      };
      rec.failed = true;
      rec.errorText = errorText;
      rec.blockedReason = blockedReason;
      finish(rec, timestamp);
      records.set(key, rec);
    }
  );
  const progress = setInterval(
    () =>
      console.log(
        `[PROGRESS] NETWORK elapsedMs=${Date.now() - startedAt} requests=${records.size + history.length} pending=${[...records.values()].filter(r => !r.complete).length}`
      ),
    1000
  );

  const targetEvents = setup.spent()
    ? undefined
    : await observeTargetEvents(cdp, ['Network'], undefined, setup.bound);
  if (targetEvents) setup.observe(targetEvents);
  let sources = noGaps();
  let ran = false;
  try {
    if (navUrl) {
      const navigation = await setup.send<{ errorText?: string }>(
        'Page.navigate',
        { url: navUrl }
      );
      if (navigation?.errorText) throw new Error(navigation.errorText);
    }
    if (!setup.spent()) {
      setup.begin('window');
      await new Promise(r => setTimeout(r, waitMs));
      ran = true;
    }
  } finally {
    setup.begin('stop');
    clearInterval(progress);
    if (targetEvents) {
      // Shared workers are checked against their own resource timing while still attached.
      sources = await captureGaps(targetEvents, sessionId =>
        [...history, ...records.values()]
          .filter(record => record.sessionId === sessionId)
          .map(record => record.url)
      );
      await targetEvents.stop();
    }
  }
  // Read as the reply is written: every row up to now, the observation's included.
  const gaps = setup.gaps(sources);
  printCaptureGaps(gaps);
  const rows = [...history, ...records.values()];
  for (const row of rows) if (!row.complete) row.ms = Date.now() - row.start;
  const failures = rows.filter(r => r.failed || (r.status ?? 0) >= 400);
  const pending = rows.filter(r => !r.complete);
  const slow = rows.filter(r => (r.ms || 0) >= SLOW_MS && !r.failed);
  const byKind: Record<string, number> = {};
  const byStatus: Record<string, number> = {};
  for (const r of rows) {
    // A request first seen failing has no kind; it counts under "undefined", as a key always did.
    const kind = String(r.kind);
    byKind[kind] = (byKind[kind] || 0) + 1;
    const key = r.failed ? 'failed' : String(r.status || 0);
    byStatus[key] = (byStatus[key] || 0) + 1;
  }

  const findings: { code: string; count: number; thresholdMs?: number }[] = [];
  if (failures.length)
    findings.push({ code: 'HTTP_FAILURES', count: failures.length });
  if (slow.length)
    findings.push({
      code: 'SLOW_REQUESTS',
      count: slow.length,
      thresholdMs: SLOW_MS,
    });
  const apiFails = failures.filter(
    f => f.kind === 'api' || /\/api\//.test(f.url || '')
  );
  if (apiFails.length)
    findings.push({ code: 'API_FAILURES', count: apiFails.length });

  let health = 100;
  health -= Math.min(50, failures.length * 15);
  health -= Math.min(30, slow.length * 5);
  health = Math.max(0, Math.round(health));

  // A shared worker missed, a related source unobserved, a setup call unanswered or the
  // connection closed: the window's coverage is not whole.
  const setupUnanswered = gaps.unanswered.filter(
    call => call.phase === 'setup'
  ).length;
  const incomplete =
    gaps.sharedWorkersNotCaptured.length +
    gaps.unobserved.length +
    setupUnanswered +
    (gaps.connectionClosed ? 1 : 0);
  const summary = {
    url: cdp.targetInfo?.url || null,
    counts: {
      requests: rows.length,
      failed: failures.length,
      slow: slow.length,
      pending: pending.length,
    },
    coverage: {
      mode: existing ? 'observation-window' : 'navigation-window',
      completed: rows.length - pending.length,
      pending: pending.length,
      redirects: history.length,
      monitorMs: Date.now() - startedAt,
      boundMs,
      // The window ran in full on an open connection, every related source was observed and
      // setup was answered.
      settled: windowSettled(ran, gaps),
      targetEvents: targetEvents?.coverage() ?? null,
      ...gaps,
    },
    byKind,
    byStatus,
    health:
      rows.length &&
      !pending.length &&
      targetEvents &&
      !targetEvents.coverage().errors.length &&
      !incomplete
        ? health
        : null,
    findings,
    failures: failures.map(f => ({
      status: f.status || 0,
      method: f.method,
      url: f.url,
      ms: f.ms,
      kind: f.kind,
      errorText: f.errorText || null,
      blockedReason: f.blockedReason || null,
    })),
    slow: slow.map(s => ({
      status: s.status,
      method: s.method,
      url: s.url,
      ms: s.ms,
      kind: s.kind,
    })),
    sample: rows.map(r => ({
      status: r.status || 0,
      method: r.method,
      url: r.url,
      ms: r.ms || 0,
      kind: r.kind,
      type: r.type,
      requestId: r.requestId,
      frameId: r.frameId,
      sessionId: r.sessionId,
      hop: r.hop,
      complete: r.complete,
      headersMs: r.headersMs,
      encodedDataLength: r.encodedDataLength,
      redirectURL: r.redirectURL,
    })),
    collectedAt: new Date().toISOString(),
  };

  if (pending.length || !rows.length || incomplete)
    console.log(
      `[FINDING] NET_INCOMPLETE pending=${pending.length} observed=${rows.length}${incomplete ? ` sharedWorkersNotCaptured=${gaps.sharedWorkersNotCaptured.length} unobserved=${gaps.unobserved.length}${setupUnanswered ? ` unanswered=${setupUnanswered}` : ''}${gaps.connectionClosed ? ` connectionClosedIn=${gaps.connectionClosed.phase}` : ''}` : ''}; observation window does not prove full-page coverage`
    );
  const artifact = join(cdp.outputDir, 'network-measure.json');
  writeFileSync(artifact, `${JSON.stringify(summary, null, 2)}\n`, {
    mode: 0o600,
  });

  console.log(
    `[METRIC] NET health=${summary.health ?? 'unavailable'} requests=${rows.length} failed=${failures.length} slow=${slow.length} kinds=${JSON.stringify(byKind)}`
  );
  for (const f of findings.slice(0, 8))
    console.log(`[FINDING] NET_${f.code} ${JSON.stringify(f)}`);
  for (const f of failures.slice(0, 5)) {
    console.log(
      `[NETWORK_ERROR] status=${f.status || 0} method=${f.method} url=${f.url}`
    );
  }
  for (const s of slow.slice(0, 5)) {
    console.log(
      `[METRIC] slow status=${s.status} method=${s.method} ms=${s.ms} kind=${s.kind} url=${s.url}`
    );
  }
  console.log(`[ARTIFACT] NETWORK_MEASURE ${artifact}`);
}
