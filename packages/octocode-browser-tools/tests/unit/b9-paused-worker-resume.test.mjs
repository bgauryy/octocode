import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { observeTargetEvents } from '../../dist/engine/target-events.mjs';

// B9: a service worker installing for the first time is auto-attached paused (waitForDebuggerOnStart),
// and Chrome answers its Network.enable only once the worker runs. A capture that awaits that answer
// before releasing the pause never releases it: sw.js is fetched only when the capture gives up.

const PAUSED = 'sw';
/** A page whose auto-attach reports one paused service worker that answers Network.enable only after resume. */
function pausedWorkerPage() {
  const cdp = new EventEmitter();
  cdp.targetInfo = { targetId: 'page', type: 'page', url: 'https://app.test/' };
  cdp.sent = [];
  let release;
  const running = new Promise(resolve => (release = resolve));
  cdp.send = async (method, params = {}, sessionId) => {
    cdp.sent.push({ method, params, sessionId });
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      cdp.emit('Target.attachedToTarget', {
        sessionId: PAUSED,
        waitingForDebugger: true,
        targetInfo: {
          targetId: `${PAUSED}-target`,
          type: 'service_worker',
          url: 'https://app.test/sw.js',
        },
      });
    if (sessionId === PAUSED && method === 'Runtime.runIfWaitingForDebugger')
      release();
    if (sessionId === PAUSED && method === 'Network.enable') await running;
    return {};
  };
  return cdp;
}
const onWorker = cdp => cdp.sent.filter(call => call.sessionId === PAUSED);
/** Every settled answer has been delivered: the fake answers within one macrotask turn. */
const settle = () => new Promise(resolve => setImmediate(resolve));

test('a paused worker is released without waiting on an answer it gives only once it runs', async () => {
  const cdp = pausedWorkerPage();
  const observing = observeTargetEvents(cdp, ['Network', 'Runtime', 'Log']);
  await settle();
  const calls = onWorker(cdp).map(call => call.method);
  const resume = calls.indexOf('Runtime.runIfWaitingForDebugger');
  assert.notEqual(resume, -1, `the pause is released; sent: ${calls}`);
  // Coverage still starts before the worker's first request: its setup goes out ahead of the release.
  for (const method of [
    'Network.enable',
    'Runtime.enable',
    'Log.enable',
    'Target.setAutoAttach',
  ]) {
    const at = calls.indexOf(method);
    assert.ok(at !== -1 && at < resume, `${method} is sent before resume`);
  }
  const observation = await observing;
  const [worker] = observation.coverage().targets;
  assert.equal(worker.resumeAcknowledged, true);
  assert.deepEqual(
    new Set(worker.enabledDomains),
    new Set(['Network', 'Runtime', 'Log'])
  );
  await observation.stop();
  assert.equal(
    onWorker(cdp).filter(
      call => call.method === 'Runtime.runIfWaitingForDebugger'
    ).length,
    1,
    'the pause is released once'
  );
  assert.equal(cdp.eventNames().length, 0);
});
