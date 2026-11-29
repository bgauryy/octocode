import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run as monitor } from '../../dist/engine/cdp-checks/live-har-monitor.mjs';
import { run as bodies } from '../../dist/engine/cdp-checks/network-body-har-fetch-check.mjs';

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
    } finally {
      rmSync(outputDir, { recursive: true, force: true });
    }
  });
}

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
