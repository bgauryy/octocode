// One request's Network events can arrive on different sessions of one capture. The event order
// below is what Chrome 159 reports for a page with a dedicated worker, a cross-site iframe and a
// shared worker (auto-attach on the page, flattened sessions). Every request must finish on the
// record its announcing session opened, or be reported apart, so networkIdle settles.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as measure } from '../../dist/engine/cdp-checks/network-measure-check.mjs';

const PAGE = 'http://app.test/';
const FRAME = 'http://frame.test/inner';
const CEILING_MS = 3000;
const IDLE_MS = 100;

/** A page session whose handlers receive events with the flattened session that reported them. */
function session(outputDir, emit) {
  const handlers = new Map();
  const target = {
    outputDir,
    targetInfo: { url: 'about:blank' },
    on(event, fn) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(fn);
    },
    off(event, fn) {
      handlers.get(event)?.delete(fn);
    },
    emit(event, params, sessionId) {
      for (const fn of handlers.get(event) ?? [])
        fn(params, sessionId ? { sessionId } : {});
    },
    async send(method) {
      if (method === 'Page.navigate') {
        setTimeout(() => emit(target));
        return { frameId: 'main' };
      }
      return {};
    },
  };
  return target;
}

const announce = (target, requestId, url, type, more = {}, sessionId) =>
  target.emit(
    'Network.requestWillBeSent',
    {
      requestId,
      type,
      frameId: 'main',
      request: { url, method: 'GET' },
      timestamp: 1,
      ...more,
    },
    sessionId
  );
const extras = (target, requestId, statusCode, sessionId) => {
  target.emit(
    'Network.requestWillBeSentExtraInfo',
    { requestId, headers: { accept: '*/*' } },
    sessionId
  );
  target.emit(
    'Network.responseReceivedExtraInfo',
    { requestId, statusCode, headers: { 'content-type': 'text/plain' } },
    sessionId
  );
};
const answer = (target, requestId, type, sessionId) =>
  target.emit(
    'Network.responseReceived',
    {
      requestId,
      type,
      hasExtraInfo: true,
      response: { status: 200, mimeType: 'text/javascript' },
    },
    sessionId
  );
const finish = (target, requestId, sessionId) =>
  target.emit('Network.loadingFinished', { requestId }, sessionId);
const attach = (target, sessionId, type, url) =>
  target.emit('Target.attachedToTarget', {
    sessionId,
    targetInfo: { targetId: sessionId, type, url },
    waitingForDebugger: true,
  });

function page(target) {
  announce(target, 'doc', PAGE, 'Document', { loaderId: 'doc' });
  extras(target, 'doc', 200);
  answer(target, 'doc', 'Document');
  finish(target, 'doc');
  // new Worker('/worker.js'): announced by the page with no document loader, answered on the worker.
  announce(target, 'worker-script', `${PAGE}worker.js`, 'Script', {
    loaderId: '',
    documentURL: `${PAGE}worker.js`,
  });
  extras(target, 'worker-script', 200);
  attach(target, 'worker', 'worker', `${PAGE}worker.js`);
  answer(target, 'worker-script', 'Script', 'worker');
  // The worker's own fetch: announced and answered on the worker, its extra info on the page.
  announce(
    target,
    'worker-fetch',
    `${PAGE}data.json`,
    'Fetch',
    { frameId: undefined },
    'worker'
  );
  finish(target, 'worker-script', 'worker');
  extras(target, 'worker-fetch', 200);
  answer(target, 'worker-fetch', 'Fetch', 'worker');
  finish(target, 'worker-fetch', 'worker');
  // A cross-site iframe: its document is announced and answered on the parent, finished on the frame.
  announce(target, 'frame-doc', FRAME, 'Document', {
    loaderId: 'frame-doc',
    frameId: 'frame',
  });
  answer(target, 'frame-doc', 'Document');
  attach(target, 'frame', 'iframe', FRAME);
  finish(target, 'frame-doc', 'frame');
  // new SharedWorker('/shared.js'): the shared worker is not a target of this page, so the page
  // sees the announcement and the network stack's response headers, never the response itself.
  announce(target, 'shared-script', `${PAGE}shared.js`, 'Script', {
    loaderId: '',
    documentURL: `${PAGE}shared.js`,
  });
  extras(target, 'shared-script', 200);
  target.emit('Page.loadEventFired', {});
}

async function observe(t, emit = page) {
  t.mock.method(console, 'log', () => {});
  const dir = mkdtempSync(join(tmpdir(), 'octo-monitor-sessions-'));
  try {
    const observed = await monitor(session(dir, emit), {
      url: PAGE,
      monitorMs: CEILING_MS,
      waitUntil: 'networkIdle',
      idleMs: IDLE_MS,
    });
    const har = JSON.parse(readFileSync(observed.harPath, 'utf8'));
    const byId = Object.fromEntries(
      har.log.entries.map(entry => [entry['_requestId'], entry])
    );
    return { observed, byId };
  } finally {
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
}

test('networkIdle settles when worker and iframe requests finish on their own sessions', async t => {
  const { observed } = await observe(t);
  assert.equal(observed.settled, true);
  assert.equal(observed.pending, 0);
  assert.ok(
    observed.summary.actualMonitorMs < CEILING_MS,
    `watched ${observed.summary.actualMonitorMs}ms`
  );
});

test('a request finishes on the record its announcing session opened', async t => {
  const { observed, byId } = await observe(t);
  for (const id of ['worker-script', 'frame-doc', 'worker-fetch']) {
    assert.equal(byId[id]['_pending'], false, id);
    assert.equal(byId[id].response.status, 200, id);
  }
  // One record per request: the worker and the frame add no second entry for the same id.
  const ids = Object.keys(byId);
  assert.equal(ids.length, observed.summary.counts.requests);
  assert.deepEqual(ids.toSorted(), [
    'doc',
    'frame-doc',
    'shared-script',
    'worker-fetch',
    'worker-script',
  ]);
  assert.equal(byId['worker-script']['_sessionId'], null);
  assert.equal(byId['worker-fetch']['_sessionId'], 'worker');
});

test('extra info reported on another session joins the request it describes', async t => {
  const { byId } = await observe(t);
  const extra = byId['worker-fetch']['_extraInfo'];
  assert.equal(extra.association, 'associated');
  assert.equal(extra.requestObserved, true);
  assert.equal(extra.responseStatus, 200);
});

test('a worker script answered to a target outside the capture is reported apart, not pending', async t => {
  const { observed, byId } = await observe(t);
  const shared = byId['shared-script'];
  assert.equal(shared['_pending'], false);
  assert.equal(shared['_answeredElsewhere'], true);
  assert.equal(shared.response.status, 200);
  const { counts } = observed.summary;
  assert.equal(counts.answeredElsewhere, 1);
  // Every request is in exactly one state.
  assert.equal(
    counts.completed +
      counts.loading +
      counts.pending +
      counts.answeredElsewhere,
    counts.requests
  );
  assert.equal(observed.answeredElsewhere, 1);
});

test('two sessions that each announce one id keep two records', async t => {
  const { byId, observed } = await observe(t, target => {
    announce(target, 'doc', PAGE, 'Document', { loaderId: 'doc' });
    answer(target, 'doc', 'Document');
    finish(target, 'doc');
    announce(target, 'same', `${PAGE}a.js`, 'Script', { loaderId: 'doc' });
    announce(target, 'same', `${FRAME}/b.js`, 'Script', {}, 'frame');
    answer(target, 'same', 'Script');
    finish(target, 'same');
    target.emit('Page.loadEventFired', {});
  });
  assert.equal(observed.summary.counts.requests, 3);
  assert.equal(observed.pending, 1);
  assert.equal(byId.doc['_pending'], false);
  assert.equal(observed.settled, false);
});

test('network-measure counts a worker script and an iframe document complete, not pending', async t => {
  t.mock.method(console, 'log', () => {});
  const saved = { url: process.env.MEASURE_URL, wait: process.env.NET_WAIT_MS };
  process.env.MEASURE_URL = PAGE;
  process.env.NET_WAIT_MS = '200';
  const dir = mkdtempSync(join(tmpdir(), 'octo-measure-sessions-'));
  try {
    await measure(
      session(dir, target => {
        announce(target, 'doc', PAGE, 'Document', { loaderId: 'doc' });
        answer(target, 'doc', 'Document');
        finish(target, 'doc');
        announce(target, 'worker-script', `${PAGE}worker.js`, 'Script', {
          loaderId: '',
        });
        attach(target, 'worker', 'worker', `${PAGE}worker.js`);
        answer(target, 'worker-script', 'Script', 'worker');
        finish(target, 'worker-script', 'worker');
        announce(target, 'frame-doc', FRAME, 'Document', {
          loaderId: 'frame-doc',
          frameId: 'frame',
        });
        answer(target, 'frame-doc', 'Document');
        attach(target, 'frame', 'iframe', FRAME);
        finish(target, 'frame-doc', 'frame');
      })
    );
    const report = JSON.parse(
      readFileSync(join(dir, 'network-measure.json'), 'utf8')
    );
    assert.equal(report.counts.requests, 3);
    assert.equal(report.counts.pending, 0);
    assert.ok(report.sample.every(row => row.complete && row.status === 200));
  } finally {
    t.mock.restoreAll();
    for (const [name, value] of [
      ['MEASURE_URL', saved.url],
      ['NET_WAIT_MS', saved.wait],
    ])
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    rmSync(dir, { recursive: true, force: true });
  }
});
