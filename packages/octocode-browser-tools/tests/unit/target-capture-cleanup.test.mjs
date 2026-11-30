import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as bodies } from '../../dist/engine/cdp-checks/network-body-har-fetch-check.mjs';
import { captureSubscriptions } from '../../dist/engine/cdp-checks/capture-subscriptions.mjs';

test('capture subscriptions deduplicate their own callbacks and preserve another observer', () => {
  const cdp = new EventEmitter();
  let calls = 0;
  const handler = () => calls++;
  const event = 'Network.loadingFinished';
  cdp.on(event, handler);
  const capture = captureSubscriptions(cdp);
  capture.on(event, handler);
  capture.on(event, handler);
  cdp.emit(event, {});
  assert.equal(calls, 2);
  capture.dispose();
  capture.dispose();
  cdp.emit(event, {});
  assert.equal(calls, 3);
  assert.deepEqual(cdp.listeners(event), [handler]);
});

for (const { name, run } of [
  { name: 'monitor', run: monitor },
  { name: 'bodies', run: bodies },
]) {
  test(`${name} releases related target capture when navigation rejects`, async () => {
    const outputDir = mkdtempSync(join(tmpdir(), 'target-capture-cleanup-'));
    const cdp = new EventEmitter();
    cdp.outputDir = outputDir;
    cdp.targetInfo = { type: 'page', url: 'https://app.test/' };
    const calls = [];
    cdp.send = async (method, params = {}, sessionId) => {
      calls.push({ method, params, sessionId });
      if (method === 'Page.navigate') throw Error('navigation rejected');
      return {};
    };
    try {
      await assert.rejects(
        run(cdp, { url: 'https://app.test/', monitorMs: 0 }),
        /navigation rejected/
      );
      assert.ok(
        calls.some(
          call =>
            call.method === 'Target.setAutoAttach' &&
            call.params.autoAttach === false
        )
      );
      assert.equal(cdp.listenerCount('Target.attachedToTarget'), 0);
      assert.equal(cdp.listenerCount('Target.detachedFromTarget'), 0);
      assert.deepEqual(
        cdp.eventNames(),
        [],
        'every capture subscription is released'
      );
    } finally {
      rmSync(outputDir, { recursive: true, force: true });
    }
  });

  for (const failure of ['subscription', 'domain'])
    test(`${name} releases partial capture setup and preserves the ${failure} failure`, async () => {
      const outputDir = mkdtempSync(join(tmpdir(), 'capture-setup-cleanup-'));
      const cdp = new EventEmitter();
      cdp.outputDir = outputDir;
      cdp.targetInfo = { type: 'page', url: 'https://app.test/' };
      const original = new Error(`${failure} setup failed`);
      const on = cdp.on.bind(cdp);
      const off = cdp.off.bind(cdp);
      let registrations = 0;
      let removals = 0;
      cdp.on = (...args) => {
        on(...args);
        if (failure === 'subscription' && ++registrations === 3) throw original;
      };
      cdp.off = (...args) => {
        off(...args);
        if (failure === 'domain' && ++removals === 1)
          throw Error('cleanup failed after removing one handler');
      };
      cdp.send = async method => {
        if (failure === 'domain' && method === 'Page.enable') throw original;
        return {};
      };
      try {
        await assert.rejects(
          run(cdp, { monitorMs: 0 }),
          error => error === original
        );
        assert.deepEqual(cdp.eventNames(), []);
      } finally {
        rmSync(outputDir, { recursive: true, force: true });
      }
    });
}

test('monitor captures synchronous domain-enable replay and removes all capture handlers', async () => {
  const outputDir = mkdtempSync(join(tmpdir(), 'capture-enable-replay-'));
  const cdp = new EventEmitter();
  cdp.outputDir = outputDir;
  cdp.targetInfo = { type: 'page', url: 'https://app.test/' };
  cdp.send = async method => {
    if (method === 'Runtime.enable') {
      cdp.emit('Runtime.consoleAPICalled', {
        type: 'error',
        args: [{ value: 'replayed error' }],
      });
      cdp.emit('Runtime.exceptionThrown', {
        exceptionDetails: { text: 'replayed exception' },
      });
    }
    if (method === 'Log.enable')
      cdp.emit('Log.entryAdded', {
        entry: { level: 'warning', text: 'replayed log' },
      });
    if (method === 'Network.enable') {
      cdp.emit('Network.requestWillBeSent', {
        requestId: 'initial',
        request: { url: 'https://app.test/api', method: 'GET' },
      });
      cdp.emit('Network.responseReceived', {
        requestId: 'initial',
        response: { status: 200 },
      });
      cdp.emit('Network.loadingFinished', { requestId: 'initial' });
    }
    return {};
  };
  try {
    await monitor(cdp, { monitorMs: 0 });
    const events = readFileSync(join(outputDir, 'events.ndjson'), 'utf8')
      .trim()
      .split('\n')
      .filter(Boolean)
      .map(JSON.parse);
    assert.deepEqual(events.map(row => row.kind).sort(), [
      'console',
      'exception',
      'log',
      'response',
    ]);
    assert.deepEqual(cdp.eventNames(), []);
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
});

test('body capture subscribes to Network and Fetch before activating either domain', async () => {
  const outputDir = mkdtempSync(join(tmpdir(), 'body-enable-replay-'));
  const cdp = new EventEmitter();
  cdp.outputDir = outputDir;
  cdp.targetInfo = { type: 'page', url: 'https://app.test/' };
  const calls = [];
  cdp.send = async (method, params) => {
    calls.push({ method, params });
    if (method === 'Network.enable') {
      cdp.emit('Network.requestWillBeSent', {
        requestId: 'initial',
        request: { url: 'https://example.test/api/data', method: 'GET' },
      });
      cdp.emit('Network.responseReceived', {
        requestId: 'initial',
        response: { status: 200 },
      });
      cdp.emit('Network.loadingFinished', { requestId: 'initial' });
    }
    if (method === 'Network.getResponseBody') return { body: 'initial body' };
    if (method === 'Fetch.enable')
      cdp.emit('Fetch.requestPaused', {
        requestId: 'paused',
        request: { url: 'https://example.test/api/data' },
      });
    if (method === 'Page.navigate') throw Error('stop after setup');
    return {};
  };
  try {
    await assert.rejects(bodies(cdp), /stop after setup/);
    assert.ok(
      calls.some(
        row =>
          row.method === 'Network.getResponseBody' &&
          row.params.requestId === 'initial'
      )
    );
    assert.ok(
      calls.some(
        row =>
          row.method === 'Fetch.fulfillRequest' &&
          row.params.requestId === 'paused'
      )
    );
    assert.deepEqual(cdp.eventNames(), []);
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
});

test('worker console and exception evidence retain their originating session', async () => {
  const outputDir = mkdtempSync(join(tmpdir(), 'worker-console-provenance-'));
  const cdp = new EventEmitter();
  cdp.outputDir = outputDir;
  cdp.targetInfo = { type: 'page', url: 'https://app.test/' };
  cdp.send = async () => ({});
  try {
    await monitor(cdp, {
      monitorMs: 0,
      onReady: async () => {
        for (const sessionId of [undefined, 'worker']) {
          cdp.emit(
            'Runtime.consoleAPICalled',
            { type: 'error', args: [{ value: 'same message' }] },
            { sessionId }
          );
          cdp.emit(
            'Runtime.exceptionThrown',
            { exceptionDetails: { text: 'same exception' } },
            { sessionId }
          );
          cdp.emit(
            'Log.entryAdded',
            { entry: { level: 'warning', text: 'same log' } },
            { sessionId }
          );
        }
      },
    });
    const events = readFileSync(join(outputDir, 'events.ndjson'), 'utf8')
      .trim()
      .split('\n')
      .map(JSON.parse);
    for (const kind of ['console', 'exception', 'log'])
      assert.deepEqual(
        events
          .filter(event => event.kind === kind)
          .map(event => event.sessionId),
        [null, 'worker']
      );
  } finally {
    rmSync(outputDir, { recursive: true, force: true });
  }
});
