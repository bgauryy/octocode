// A page that starts a SharedWorker: the worker is not auto-attached to the page, so its own
// requests reach a capture only when the capture attaches to the worker's target. The fake below
// follows Chrome 159 on a page session: target discovery reports the shared worker, the page
// announces the worker's script under the worker's target id, and a session reports Network
// events only after Network.enable on that session. A capture must record the worker's requests
// (and stay unsettled while one is unfinished) or name the worker whose requests it missed.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { observeTargetEvents } from '../../dist/engine/target-events.mjs';

const PAGE = 'http://app.test/';
const SCRIPT = `${PAGE}shared.js`;
const WORKER = 'SHARED-WORKER-TARGET';
const WORKER_SESSION = 'shared-worker-session';
const CEILING_MS = 1500;
const IDLE_MS = 100;

/**
 * A page session. `worker` describes the shared worker's own traffic: `requests` it starts once
 * its script ran, which of them finish, and `runsBeforeAttach` when the script finished and the
 * worker ran before any capture could attach, `fetchesBeforeEnable` when the worker fetched
 * before Network applied on its session although its script finished there afterwards.
 * `existing` reports the worker as already running when discovery starts (no request in the
 * capture loads its script). `refuseAttach` makes Target.attachToTarget fail. The worker's
 * resource timing lists every request it completed, seen or not.
 */
function session(outputDir, worker) {
  const handlers = new Map();
  const enabled = new Set();
  let discovering = false;
  let attached = false;
  let ran = false;
  let fetched = false;
  const completed = [];
  const sent = [];
  const emit = (event, params, sessionId) => {
    if (event.startsWith('Network.') && !enabled.has(sessionId ?? null)) return;
    const meta = sessionId ? { sessionId } : {};
    for (const fn of handlers.get(event) ?? []) fn(params, meta);
    for (const fn of handlers.get('*') ?? []) fn(event, params, meta);
  };
  const workerInfo = {
    targetId: WORKER,
    type: 'shared_worker',
    url: SCRIPT,
    attached: false,
    browserContextId: 'ctx',
  };
  // The worker's script finished loading, then the worker ran and fetched.
  const runWorker = () => {
    if (ran) return;
    ran = true;
    emit('Network.loadingFinished', { requestId: WORKER }, WORKER_SESSION);
    fetchAll();
  };
  const fetchAll = () => {
    if (fetched) return;
    fetched = true;
    for (const [index, path] of worker.requests.entries()) {
      const requestId = `worker-${index}`;
      emit(
        'Network.requestWillBeSent',
        {
          requestId,
          loaderId: '',
          type: 'Fetch',
          request: { url: `${PAGE}${path}`, method: 'GET' },
          timestamp: 1,
        },
        WORKER_SESSION
      );
      if (!worker.finishes.includes(path)) continue;
      completed.push({ name: `${PAGE}${path}`, at: Date.now() });
      emit(
        'Network.responseReceived',
        {
          requestId,
          type: 'Fetch',
          response: { status: 200, mimeType: 'application/json' },
        },
        WORKER_SESSION
      );
      emit('Network.loadingFinished', { requestId }, WORKER_SESSION);
    }
  };
  const load = () => {
    emit('Network.requestWillBeSent', {
      requestId: 'doc',
      loaderId: 'doc',
      frameId: 'main',
      type: 'Document',
      request: { url: PAGE, method: 'GET' },
      timestamp: 1,
    });
    emit('Network.responseReceived', {
      requestId: 'doc',
      type: 'Document',
      response: { status: 200, mimeType: 'text/html' },
    });
    emit('Network.loadingFinished', { requestId: 'doc' });
    // new SharedWorker('/shared.js'): the target appears, then the page announces its script.
    if (discovering && !worker.existing)
      emit('Target.targetCreated', { targetInfo: workerInfo });
    if (!worker.existing) {
      emit('Network.requestWillBeSent', {
        requestId: WORKER,
        loaderId: '',
        frameId: 'main',
        type: 'Other',
        request: { url: SCRIPT, method: 'GET' },
        timestamp: 1,
      });
      emit('Network.responseReceivedExtraInfo', {
        requestId: WORKER,
        statusCode: 200,
        headers: { 'content-type': 'text/javascript' },
      });
    }
    if (worker.runsBeforeAttach) runWorker();
    if (worker.fetchesBeforeEnable) fetchAll();
    emit('Page.loadEventFired', {});
  };
  const target = {
    outputDir,
    sent,
    targetInfo: { url: 'about:blank', type: 'page' },
    on(event, fn) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(fn);
    },
    off(event, fn) {
      handlers.get(event)?.delete(fn);
    },
    async send(method, params = {}, sessionId) {
      sent.push([method, params, sessionId ?? null]);
      if (method === 'Network.enable') {
        // A command takes effect once Chrome receives it, after events already in flight.
        await new Promise(setImmediate);
        enabled.add(sessionId ?? null);
        // The worker starts its script only after the capture's attachment took effect.
        if (sessionId === WORKER_SESSION && !worker.existing)
          setImmediate(runWorker);
        return {};
      }
      if (method === 'Runtime.evaluate' && sessionId === WORKER_SESSION)
        return { result: { type: 'object', value: [...completed] } };
      if (method === 'Target.getTargetInfo')
        return {
          targetInfo: {
            targetId: 'page',
            type: 'page',
            browserContextId: 'ctx',
          },
        };
      if (method === 'Target.setDiscoverTargets') {
        discovering = params.discover;
        if (discovering && worker.existing)
          emit('Target.targetCreated', { targetInfo: workerInfo });
        return {};
      }
      if (method === 'Target.attachToTarget') {
        if (worker.refuseAttach || params.targetId !== WORKER)
          throw new Error('No target with given id found');
        attached = true;
        emit('Target.attachedToTarget', {
          sessionId: WORKER_SESSION,
          targetInfo: { ...workerInfo, attached },
          waitingForDebugger: false,
        });
        return { sessionId: WORKER_SESSION };
      }
      if (method === 'Page.navigate') {
        setImmediate(load);
        return { frameId: 'main' };
      }
      return {};
    },
  };
  return target;
}

async function observe(t, worker) {
  const lines = [];
  t.mock.method(console, 'log', line => lines.push(String(line)));
  const write = process.stdout.write;
  // Keep the monitor's tagged lines; pass the test reporter's output through.
  process.stdout.write = (chunk, ...rest) =>
    String(chunk).startsWith('[')
      ? (lines.push(String(chunk)), true)
      : write.call(process.stdout, chunk, ...rest);
  const dir = mkdtempSync(join(tmpdir(), 'octo-b10-'));
  try {
    const cdp = session(dir, worker);
    const observed = await monitor(cdp, {
      url: PAGE,
      monitorMs: CEILING_MS,
      waitUntil: 'networkIdle',
      idleMs: IDLE_MS,
    });
    const har = JSON.parse(readFileSync(observed.harPath, 'utf8'));
    return { observed, entries: har.log.entries, lines, sent: cdp.sent };
  } finally {
    process.stdout.write = write;
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
}

const path = entry => new URL(entry.request.url).pathname.slice(1);

test("a shared worker's own requests are captured on its session and joined like other sessions", async t => {
  const worker = { requests: ['data.json'], finishes: ['data.json'] };
  const { observed, entries } = await observe(t, worker);
  const fetched = entries.filter(
    entry => entry['_sessionId'] === WORKER_SESSION
  );
  assert.deepEqual(fetched.map(path), worker.requests);
  for (const entry of fetched) assert.equal(entry['_pending'], false);
  // The script the page announced finished on the worker's session: one record, not apart.
  const script = entries.filter(entry => entry.request.url === SCRIPT);
  assert.equal(script.length, 1);
  assert.equal(script[0]['_pending'], false);
  assert.equal(script[0]['_answeredElsewhere'], undefined);
  assert.equal(observed.answeredElsewhere, 0);
  // Its script finished on its own session: Network was on there before it ran.
  assert.deepEqual(observed.unobserved, []);
  assert.equal(observed.settled, true);
  assert.deepEqual(observed.sharedWorkersNotCaptured, []);
});

test('a capture never settles while a shared worker request it captured is unfinished', async t => {
  const worker = {
    requests: ['data.json', 'stall'],
    finishes: ['data.json'],
  };
  const { observed, entries } = await observe(t, worker);
  const open = entries.filter(
    entry => entry['_sessionId'] === WORKER_SESSION && entry['_pending']
  );
  assert.deepEqual(
    open.map(path),
    worker.requests.filter(request => !worker.finishes.includes(request))
  );
  assert.equal(observed.settled, false);
  assert.equal(observed.pending, open.length);
});

test('a shared worker that ran before the capture attached is named, with the requests it completed unseen', async t => {
  const worker = {
    requests: ['data.json', 'stall'],
    finishes: ['data.json'],
    runsBeforeAttach: true,
  };
  const { observed, lines } = await observe(t, worker);
  // Its unfinished request began unseen: no pending request shows it, so the window is not
  // proven settled and the worker is named as the source it could not observe.
  assert.equal(observed.pending, 0);
  assert.equal(observed.settled, false);
  assert.deepEqual(
    observed.unobserved.map(row => [row.type, row.url]),
    [['shared_worker', SCRIPT]]
  );
  assert.ok(
    lines.some(
      line =>
        line.startsWith('[FINDING] UNOBSERVED_SOURCE') && line.includes(SCRIPT)
    ),
    lines.join('\n')
  );
  assert.deepEqual(
    observed.sharedWorkersNotCaptured.map(row => row.url),
    [SCRIPT]
  );
  assert.deepEqual(
    observed.sharedWorkersNotCaptured[0].missed,
    worker.finishes.map(request => `${PAGE}${request}`)
  );
  assert.ok(
    lines.some(
      line =>
        line.startsWith('[FINDING] SHARED_WORKER_NOT_CAPTURED') &&
        line.includes(SCRIPT)
    ),
    lines.join('\n')
  );
});

test('a shared worker the capture cannot attach to is named', async t => {
  const worker = { requests: ['stall'], finishes: [], refuseAttach: true };
  const { observed } = await observe(t, worker);
  const [row, ...rest] = observed.sharedWorkersNotCaptured;
  assert.equal(rest.length, 0);
  assert.equal(row.url, SCRIPT);
  assert.match(row.reason, /attach/i);
  // Its requests were never visible: the window is not proven settled.
  assert.equal(observed.settled, false);
  assert.deepEqual(
    observed.unobserved.map(source => source.url),
    [SCRIPT]
  );
});

test('a shared worker already running before the capture and unrelated to the page is listed once as such, not as a miss', async t => {
  const worker = { requests: ['stall'], finishes: [], existing: true };
  const { observed, sent } = await observe(t, worker);
  const rows = observed.summary.targetEvents.sharedWorkers;
  assert.deepEqual(
    rows.map(row => [row.url, row.existedBeforeCapture, row.related]),
    [[SCRIPT, true, false]]
  );
  assert.equal(rows[0].captured, false);
  assert.match(rows[0].reason, /before this capture/);
  assert.deepEqual(observed.sharedWorkersNotCaptured, []);
  // No request in the capture proves the worker belongs to the page: no attachment.
  assert.ok(!sent.some(([method]) => method === 'Target.attachToTarget'));
});

test('a shared worker request that ran before Network applied on its session is named as missed', async t => {
  const worker = {
    requests: ['data.json'],
    finishes: ['data.json'],
    fetchesBeforeEnable: true,
  };
  const { observed, entries } = await observe(t, worker);
  // The script still finished on the worker's session: only the worker's own timing shows the gap.
  assert.equal(
    entries.filter(entry => entry['_sessionId'] === WORKER_SESSION).length,
    0
  );
  const [row, ...rest] = observed.sharedWorkersNotCaptured;
  assert.equal(rest.length, 0);
  assert.equal(row.url, SCRIPT);
  assert.deepEqual(
    row.missed,
    worker.finishes.map(request => `${PAGE}${request}`)
  );
});

test('a shared worker that outlives one capture is listed once in the next, which checks only its own window', async t => {
  t.mock.method(console, 'log', () => {});
  const write = process.stdout.write;
  process.stdout.write = (chunk, ...rest) =>
    String(chunk).startsWith('[')
      ? true
      : write.call(process.stdout, chunk, ...rest);
  const dir = mkdtempSync(join(tmpdir(), 'octo-b10-'));
  const worker = { requests: ['data.json'], finishes: ['data.json'] };
  const cdp = session(dir, worker);
  // Another owner (stealth) keeps the controller, its discovery and the worker's session alive.
  const held = await observeTargetEvents(cdp, [], async () => {});
  const capture = async name => {
    cdp.outputDir = join(dir, name);
    mkdirSync(cdp.outputDir);
    return monitor(cdp, {
      url: PAGE,
      monitorMs: CEILING_MS,
      waitUntil: 'networkIdle',
      idleMs: IDLE_MS,
    });
  };
  try {
    const first = await capture('first');
    assert.equal(first.settled, true);
    // The page loads again and connects to the worker that is still running: no script request.
    worker.existing = true;
    const second = await capture('second');
    const rows = second.summary.targetEvents.sharedWorkers;
    assert.equal(rows.length, 1, JSON.stringify(rows));
    assert.equal(rows[0].targetId, WORKER);
    assert.equal(rows[0].existedBeforeCapture, true);
    assert.equal(rows[0].captured, true);
    // What it loaded before this capture began is not this capture's miss.
    assert.deepEqual(second.sharedWorkersNotCaptured, []);
    assert.deepEqual(second.unobserved, []);
    assert.equal(second.settled, true);
  } finally {
    await held.stop();
    process.stdout.write = write;
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
});
