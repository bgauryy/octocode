import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';

const PAGE = 'http://fixture.test/';
// The HAR custom field that marks an entry pending.
const PENDING = '_pending';
const CEILING_MS = 30000;

/** A session whose Page.navigate answers and then emits the page's network events. */
function session(outputDir, emit) {
  const handlers = new Map();
  const target = {
    outputDir,
    targetInfo: { url: 'about:blank' },
    on: (event, fn) => handlers.set(event, fn),
    off: () => {},
    emit: (event, data) => handlers.get(event)?.(data, {}),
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

const request = (target, requestId, url, type) =>
  target.emit('Network.requestWillBeSent', {
    requestId,
    frameId: 'main',
    type,
    request: { url, method: 'GET' },
    timestamp: 1,
  });
const respond = (target, requestId, status, type) =>
  target.emit('Network.responseReceived', {
    requestId,
    type,
    response: { status, mimeType: 'application/json' },
  });

// The page the rating used: the document, two fetches the server answered (200 and 404) whose
// bodies had not finished when the page fired load, one fetch never answered, and one refused.
function page(target) {
  request(target, 'doc', PAGE, 'Document');
  respond(target, 'doc', 200, 'Document');
  target.emit('Network.loadingFinished', { requestId: 'doc' });
  request(target, 'data', `${PAGE}data.json`, 'Fetch');
  respond(target, 'data', 200, 'Fetch');
  request(target, 'missing', `${PAGE}missing.json`, 'Fetch');
  respond(target, 'missing', 404, 'Fetch');
  request(target, 'hanging', `${PAGE}hanging.json`, 'Fetch');
  request(target, 'refused', `${PAGE}refused.json`, 'Fetch');
  target.emit('Network.loadingFailed', {
    requestId: 'refused',
    errorText: 'net::ERR_CONNECTION_REFUSED',
  });
  target.emit('Page.loadEventFired', {});
}

async function observe(t) {
  const lines = [];
  t.mock.method(console, 'log', line => lines.push(String(line)));
  const dir = mkdtempSync(join(tmpdir(), 'octo-monitor-window-'));
  try {
    const observed = await monitor(session(dir, page), {
      url: PAGE,
      monitorMs: CEILING_MS,
      waitUntil: 'load',
    });
    const har = JSON.parse(readFileSync(observed.harPath, 'utf8'));
    return { observed, har, lines };
  } finally {
    t.mock.restoreAll();
    rmSync(dir, { recursive: true, force: true });
  }
}

test('a window that ends at load states the time it watched, not its ceiling', async t => {
  const { observed, lines } = await observe(t);
  const metric = lines.filter(line =>
    line.startsWith('[METRIC] live-monitor ')
  );
  assert.equal(metric.length, 1, lines.join('\n'));
  const watched = Number(metric[0].match(/ monitoredMs=(\d+)/)?.[1]);
  assert.ok(Number.isSafeInteger(watched), metric[0]);
  assert.ok(watched < CEILING_MS, metric[0]);
  assert.equal(watched, observed.summary.actualMonitorMs);
  assert.match(metric[0], new RegExp(` limitMs=${CEILING_MS}\\b`));
  assert.match(metric[0], / waitUntil=load settled=true\b/);
  assert.doesNotMatch(metric[0], /durationMs=/);
});

test('only a request with no response and no failure is pending, and a failed request is not', async t => {
  const { observed, har } = await observe(t);
  const pendingUrls = har.log.entries
    .filter(entry => entry[PENDING])
    .map(entry => entry.request.url);
  assert.deepEqual(pendingUrls, [`${PAGE}hanging.json`]);
  assert.equal(observed.pending, pendingUrls.length);
  const { counts, failures } = observed.summary;
  assert.equal(counts.pending, pendingUrls.length);
  // Every request is in exactly one state: finished or failed, answered with its body still loading, or pending.
  assert.equal(
    counts.completed + counts.loading + counts.pending,
    counts.requests
  );
  const failed = failures.map(row => row.url);
  assert.deepEqual(failed.toSorted(), [
    `${PAGE}missing.json`,
    `${PAGE}refused.json`,
  ]);
  assert.ok(failed.every(url => !pendingUrls.includes(url)));
});
