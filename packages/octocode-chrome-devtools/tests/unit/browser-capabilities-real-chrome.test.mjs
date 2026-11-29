// Release scenarios use the existing fresh-profile MCP fixture, never a user's browser profile.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { basename } from 'node:path';
import { skip, withSite } from './tool-depth-fixture.mjs';

const artifact = (reply, read, name) => {
  const manifest = JSON.parse(read(reply.evidence));
  const row = manifest.artifacts.find(entry => basename(entry.path) === name);
  assert.ok(row, `Missing artifact ${name}`);
  return readFileSync(row.path, 'utf8');
};
const resultOf = (reply, read) => {
  const row = reply.flow.steps[0];
  return row.data?.next?.query?.file
    ? JSON.parse(read(row.data.next.query.file))
    : row.data;
};
const sha = text => createHash('sha256').update(text).digest('hex');

test(
  'concurrent downloads with one suggested name preserve both exact byte artifacts',
  { skip, timeout: 90000 },
  async () => {
    const payloads = ['/first.bin', '/second.bin'];
    const routes = Object.fromEntries(
      payloads.map(path => [
        path,
        {
          contentType: 'application/octet-stream',
          headers: { 'content-disposition': 'attachment; filename="same.bin"' },
          body: `fixture bytes for ${path}\n`,
        },
      ])
    );
    routes['/downloads.html'] = {
      body: `<!doctype html><button id=get onclick='for(const path of ${JSON.stringify(payloads)}){const frame=document.createElement("iframe");frame.src=path;document.body.append(frame)}'>Download both</button>`,
    };
    await withSite(
      async ({ connection, base, ok, read }) => {
        const reply = await ok('check', {
          connection,
          recipe: 'downloads',
          options: {
            DL_URL: `${base}/downloads.html`,
            DL_CLICK_SELECTOR: '#get',
            DL_MS: 15000,
            DL_ACKNOWLEDGE: true,
          },
        });
        const rows = JSON.parse(artifact(reply, read, 'downloads-index.json'));
        assert.equal(rows.length, payloads.length);
        assert.equal(new Set(rows.map(row => row.file)).size, payloads.length);
        for (const row of rows) {
          const expected = routes[new URL(row.url).pathname].body;
          assert.equal(row.state, 'completed');
          assert.equal(row.suggestedFilename, 'same.bin');
          assert.equal(row.sha256, sha(expected));
          assert.equal(row.bytes, Buffer.byteLength(expected));
          assert.equal(artifact(reply, read, basename(row.file)), expected);
        }
      },
      { routes }
    );
  }
);

test(
  'related dedicated and nested workers retain session provenance and declared domain coverage',
  { skip, timeout: 90000 },
  async () => {
    const routes = {
      '/workers.html': {
        body: '<!doctype html><output id=ready>starting</output><script>const w=new Worker("/parent-worker.js");w.onmessage=()=>ready.textContent="workers-ready";</script>',
      },
      '/parent-worker.js': {
        contentType: 'text/javascript',
        body: 'console.error("parent-worker-marker"); const nested=new Worker("/nested-worker.js"); Promise.all([fetch("/worker-data"),new Promise(r=>nested.onmessage=r)]).then(()=>postMessage("ready"));',
      },
      '/nested-worker.js': {
        contentType: 'text/javascript',
        body: 'console.error("nested-worker-marker");fetch("/nested-data").then(()=>postMessage("ready"));',
      },
      '/worker-data': { contentType: 'text/plain', body: 'parent response' },
      '/nested-data': { contentType: 'text/plain', body: 'nested response' },
      '/unrelated.html': {
        body: '<!doctype html><script>new Worker("/unrelated-worker.js")</script>',
      },
      '/unrelated-worker.js': {
        contentType: 'text/javascript',
        body: 'console.error("unrelated-worker-marker");',
      },
    };
    await withSite(
      async ({ connection, base, ok, read }) => {
        const identity = resultOf(
          await ok('cdp', { connection, method: 'Target.getTargetInfo' }),
          read
        );
        const selected = {
          ...connection,
          target: identity.targetInfo.targetId,
        };
        await ok('cdp', {
          connection: selected,
          method: 'Target.createTarget',
          params: { url: `${base}/unrelated.html` },
          acknowledge: true,
        });
        const reply = await ok('run', {
          connection: selected,
          plan: {
            observe: { network: true },
            steps: [
              { op: 'goto', url: `${base}/workers.html` },
              {
                op: 'wait',
                selector: '#ready',
                value: 'workers-ready',
                timeoutMs: 15000,
              },
            ],
          },
        });
        const summary = JSON.parse(
          artifact(reply, read, 'network-summary.json')
        );
        const coverage = summary.targetEvents;
        const parent = coverage.targets.find(
          row => row.url === `${base}/parent-worker.js`
        );
        const nested = coverage.targets.find(
          row => row.url === `${base}/nested-worker.js`
        );
        assert.ok(parent && nested, JSON.stringify(coverage));
        assert.equal(parent.type, 'worker');
        assert.equal(nested.type, 'worker');
        assert.equal(nested.parentSessionId, parent.sessionId);
        assert.equal(
          coverage.targets.some(row => row.url.includes('unrelated')),
          false
        );
        const events = artifact(reply, read, 'events.ndjson')
          .trim()
          .split('\n')
          .filter(Boolean)
          .map(line => JSON.parse(line));
        const har = JSON.parse(artifact(reply, read, 'live-network.har'));
        for (const [worker, marker, path] of [
          [parent, 'parent-worker-marker', '/worker-data'],
          [nested, 'nested-worker-marker', '/nested-data'],
        ]) {
          assert.ok(worker.enabledDomains.includes('Runtime'));
          assert.ok(
            worker.enabledDomains.includes('Network') ||
              worker.unavailableDomains.some(row => row.domain === 'Network')
          );
          assert.ok(
            events.some(
              row =>
                row.sessionId === worker.sessionId &&
                JSON.stringify(row).includes(marker)
            ),
            marker
          );
          if (worker.enabledDomains.includes('Network'))
            assert.ok(
              har.log.entries.some(
                entry =>
                  entry['_sessionId'] === worker.sessionId &&
                  entry.request.url === `${base}${path}`
              ),
              `${marker}: enabled Network must retain the worker request`
            );
        }
        assert.equal(
          events.some(row =>
            JSON.stringify(row).includes('unrelated-worker-marker')
          ),
          false
        );
        assert.equal(coverage.newTargetsPausedDuringSetup, true);
        assert.equal(
          coverage.sharedAndServiceWorkersRequireProtocolRelationship,
          true
        );
      },
      { routes }
    );
  }
);

test(
  'storage inventory includes an activated registration from the selected page storage key',
  { skip, timeout: 90000 },
  async () => {
    const routes = {
      '/storage.html': {
        body: '<!doctype html><output id=ready>starting</output><script>(async()=>{await navigator.serviceWorker.register("/sw.js");await navigator.serviceWorker.ready;await (await caches.open("fixture-cache")).put("/cached",new Response("private-fixture-value"));ready.textContent="storage-ready"})()</script>',
      },
      '/sw.js': {
        contentType: 'text/javascript',
        body: 'self.addEventListener("install",()=>self.skipWaiting());self.addEventListener("activate",event=>event.waitUntil(self.clients.claim()));',
      },
    };
    await withSite(
      async ({ connection, base, ok, read }) => {
        await ok('run', {
          connection,
          plan: {
            steps: [
              { op: 'goto', url: `${base}/storage.html` },
              {
                op: 'wait',
                selector: '#ready',
                value: 'storage-ready',
                timeoutMs: 15000,
              },
            ],
          },
        });
        const reply = await ok('check', { connection, recipe: 'storage-dump' });
        const data = JSON.parse(artifact(reply, read, 'storage-dump.json'));
        assert.equal(data.complete, true, JSON.stringify(data.errors));
        const worker = data.serviceWorkers.find(
          row => row.scopeURL === `${base}/`
        );
        assert.ok(worker, JSON.stringify(data.serviceWorkers));
        assert.ok(
          worker.versions.some(
            row => row.role === 'active' && row.scriptURL === `${base}/sw.js`
          )
        );
        assert.equal(
          JSON.stringify(data).includes('private-fixture-value'),
          false
        );
      },
      { routes }
    );
  }
);
