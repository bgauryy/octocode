// B14: a networkIdle capture stops at its bound. A related target whose setup Chrome never answers
// (here a service worker that never answers Network.enable) must neither hold the capture past
// monitorMs nor let it report settled: the window could not see that target's requests.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';

const PAGE = 'http://app.test/';
const SW = `${PAGE}sw.js`;
const CEILING_MS = 400;
const IDLE_MS = 50;

/** A page whose load attaches a paused service worker that answers nothing on Network. */
function session(outputDir) {
  const handlers = new Map();
  const unanswered = [];
  const emit = (event, params, meta = {}) => {
    for (const fn of handlers.get(event) ?? []) fn(params, meta);
    for (const fn of handlers.get('*') ?? []) fn(event, params, meta);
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
    emit('Target.attachedToTarget', {
      sessionId: 'sw',
      waitingForDebugger: true,
      targetInfo: { targetId: 'sw-target', type: 'service_worker', url: SW },
    });
    emit('Page.loadEventFired', {});
  };
  return {
    outputDir,
    unanswered,
    targetInfo: { url: 'about:blank', type: 'page' },
    on(event, fn) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(fn);
    },
    off(event, fn) {
      handlers.get(event)?.delete(fn);
    },
    async send(method, _params, sessionId) {
      if (sessionId === 'sw' && method === 'Network.enable') {
        unanswered.push(method);
        return new Promise(() => {});
      }
      if (method === 'Page.navigate') {
        setImmediate(load);
        return { frameId: 'main' };
      }
      return {};
    },
  };
}

test('a capture stops at its bound and does not claim settled while a related target never answered its setup', async t => {
  t.mock.method(console, 'log', () => {});
  const write = process.stdout.write;
  process.stdout.write = (chunk, ...rest) =>
    String(chunk).startsWith('[')
      ? true
      : write.call(process.stdout, chunk, ...rest);
  const dir = mkdtempSync(join(tmpdir(), 'octo-b14-'));
  try {
    const cdp = session(dir);
    const observed = await monitor(cdp, {
      url: PAGE,
      monitorMs: CEILING_MS,
      waitUntil: 'networkIdle',
      idleMs: IDLE_MS,
    });
    // It returned although the worker's Network.enable is still unanswered.
    assert.deepEqual(cdp.unanswered, ['Network.enable']);
    assert.equal(observed.loaded, true);
    assert.equal(observed.pending, 0);
    // The window could not see the worker's requests: it waited to its bound and claims nothing.
    assert.ok(observed.summary.actualMonitorMs >= CEILING_MS);
    assert.equal(observed.settled, false);
    assert.deepEqual(
      observed.unobserved.map(row => [row.type, row.url]),
      [['service_worker', SW]]
    );
    assert.match(observed.unobserved[0].reason, /Network/);
  } finally {
    process.stdout.write = write;
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
});
