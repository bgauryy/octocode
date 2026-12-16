import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { observeTargetEvents } from '../../dist/engine/target-events.mjs';
import { applyStealthPatches } from '../../dist/engine/undercover.mjs';

function fixture(handler = () => ({})) {
  const cdp = new EventEmitter();
  cdp.targetInfo = { targetId: 'page', type: 'page', url: 'https://app.test/' };
  cdp.sent = [];
  cdp.send = async (method, params = {}, sessionId, options) => {
    cdp.sent.push({ method, params, sessionId, options });
    return handler(method, params, sessionId, cdp) ?? {};
  };
  return cdp;
}
const attach = (cdp, sessionId, type = 'worker', parentSessionId) =>
  cdp.emit(
    'Target.attachedToTarget',
    {
      sessionId,
      waitingForDebugger: true,
      targetInfo: {
        targetId: `${sessionId}-target`,
        type,
        url: `https://app.test/${sessionId}`,
      },
    },
    parentSessionId ? { sessionId: parentSessionId } : {}
  );
const resumed = cdp =>
  cdp.sent.filter(call => call.method === 'Runtime.runIfWaitingForDebugger');

test('related capture recursively enables worker and iframe sessions, excluding unknown parents and pages', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach) {
      if (!sessionId) {
        attach(cdp, 'frame', 'iframe');
        attach(cdp, 'worker');
        attach(cdp, 'shared', 'shared_worker');
        attach(cdp, 'service', 'service_worker');
        attach(cdp, 'foreign', 'worker', 'unknown-parent');
        attach(cdp, 'popup', 'page');
      }
      if (sessionId === 'worker') attach(cdp, 'nested', 'worker', 'worker');
    }
    return {};
  });
  const observation = await observeTargetEvents(cdp, ['Network', 'Runtime']);
  const network = cdp.sent
    .filter(call => call.method === 'Network.enable')
    .map(call => call.sessionId);
  assert.deepEqual(
    new Set(network),
    new Set(['frame', 'worker', 'shared', 'service', 'nested'])
  );
  assert.ok(!cdp.sent.some(call => call.sessionId === 'foreign'));
  assert.equal(
    resumed(cdp).filter(call => call.sessionId === 'popup').length,
    1,
    'an unexpected owned paused target is released'
  );
  assert.equal(
    observation.coverage().targets.find(row => row.sessionId === 'nested')
      .parentSessionId,
    'worker'
  );
  assert.equal(
    cdp.sent.find(call => call.method === 'Target.setAutoAttach').params
      .waitForDebuggerOnStart,
    true
  );
  assert.deepEqual(
    cdp.sent
      .find(call => call.method === 'Target.setAutoAttach')
      .params.filter.at(-1),
    { exclude: true }
  );
  await observation.stop();
  assert.equal(cdp.eventNames().length, 0);
  assert.equal(
    new Set(resumed(cdp).map(call => call.sessionId)).size,
    resumed(cdp).length
  );
});

test('a refused domain does not block other domains, recursion or child resume', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'worker');
    if (method === 'Network.enable' && sessionId)
      throw Error('Network unavailable');
    return {};
  });
  const observation = await observeTargetEvents(cdp, ['Network', 'Runtime']);
  const worker = observation.coverage().targets[0];
  assert.deepEqual(worker.enabledDomains, ['Runtime']);
  assert.equal(worker.unavailableDomains[0].domain, 'Network');
  assert.equal(resumed(cdp).length, 1);
  await observation.stop();
});

test('browser-root observation refuses a global auto-attach scope', async () => {
  const cdp = fixture();
  cdp.targetInfo.type = 'browser';
  const observation = await observeTargetEvents(cdp);
  assert.equal(cdp.sent.length, 0);
  assert.match(observation.coverage().errors[0].error, /selected.*target/i);
  await observation.stop();
});

test('shared leases preserve preparation and other domains, and enable existing children for a later capture', async () => {
  const prepared = [];
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'worker');
    return {};
  });
  const stealth = await observeTargetEvents(cdp, [], async target => {
    prepared.push(target.sessionId);
  });
  const wrapped = Object.assign({}, cdp, {
    on: cdp.on.bind(cdp),
    off: cdp.off.bind(cdp),
  });
  const first = await observeTargetEvents(wrapped, ['Network', 'Runtime']);
  const second = await observeTargetEvents(wrapped, ['Network']);
  assert.deepEqual(prepared, ['worker']);
  assert.equal(
    cdp.sent.filter(call => call.method === 'Network.enable').length,
    1
  );
  assert.equal(resumed(cdp).length, 1);
  await first.stop();
  assert.ok(
    cdp.sent.some(
      call => call.method === 'Runtime.disable' && call.sessionId === 'worker'
    )
  );
  assert.ok(!cdp.sent.some(call => call.method === 'Network.disable'));
  await second.stop();
  assert.equal(
    cdp.sent.filter(call => call.method === 'Network.disable').length,
    1
  );
  assert.ok(
    !cdp.sent.some(
      call =>
        call.method === 'Target.setAutoAttach' &&
        call.params.autoAttach === false
    )
  );
  await stealth.stop();
  assert.ok(
    cdp.sent.some(
      call =>
        call.method === 'Target.setAutoAttach' &&
        call.params.autoAttach === false
    )
  );
  assert.equal(cdp.eventNames().length, 0);
});

test('stop drains in-flight setup and late children without enabling or stranding them', async () => {
  const barrier = Promise.withResolvers();
  const entered = Promise.withResolvers();
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Network.enable') {
      entered.resolve();
      return barrier.promise;
    }
    if (method === 'Target.setAutoAttach' && !params.autoAttach && !sessionId)
      attach(cdp, 'late');
    return {};
  });
  const observation = await observeTargetEvents(cdp);
  attach(cdp, 'worker');
  await entered.promise;
  const stopped = observation.stop();
  assert.equal(
    observation.stop(),
    stopped,
    'concurrent cleanup shares one owner'
  );
  barrier.resolve({});
  await stopped;
  // The worker's setup went out ahead of its resume; cleanup turns its recursion off again.
  const onWorker = cdp.sent
    .filter(call => call.sessionId === 'worker')
    .map(call =>
      call.method === 'Target.setAutoAttach'
        ? `${call.method}:${call.params.autoAttach}`
        : call.method
    );
  const resumeAt = onWorker.indexOf('Runtime.runIfWaitingForDebugger');
  const recursion = onWorker.indexOf('Target.setAutoAttach:true');
  assert.ok(recursion !== -1 && recursion < resumeAt, String(onWorker));
  assert.ok(
    onWorker.indexOf('Target.setAutoAttach:false') > resumeAt,
    String(onWorker)
  );
  assert.ok(
    !cdp.sent.some(
      call => call.method === 'Network.enable' && call.sessionId === 'late'
    )
  );
  assert.deepEqual(
    new Set(resumed(cdp).map(call => call.sessionId)),
    new Set(['worker', 'late'])
  );
  assert.equal(cdp.eventNames().length, 0);
});

test('stealth preparation and capture domains go out before their single owner resumes a new worker', async () => {
  const override = Promise.withResolvers();
  const overrideStarted = Promise.withResolvers();
  const network = Promise.withResolvers();
  const networkStarted = Promise.withResolvers();
  const running = Promise.withResolvers();
  const cdp = fixture((method, _params, sessionId) => {
    if (method === 'Target.createTarget') return { targetId: 'probe' };
    if (method === 'Target.attachToTarget') return { sessionId: 'probe' };
    if (method === 'Runtime.evaluate' && sessionId === 'probe')
      return {
        result: {
          value: { userAgent: 'Chrome/155', platform: 'Linux', metadata: {} },
        },
      };
    if (method === 'Runtime.evaluate')
      return {
        result: {
          value: {
            width: 100,
            height: 100,
            screenWidth: 100,
            screenHeight: 100,
          },
        },
      };
    if (method === 'Network.setUserAgentOverride' && sessionId === 'worker') {
      overrideStarted.resolve();
      return override.promise;
    }
    if (method === 'Network.enable' && sessionId === 'worker') {
      networkStarted.resolve();
      return network.promise;
    }
    if (method === 'Runtime.runIfWaitingForDebugger') running.resolve();
    return {};
  });
  await applyStealthPatches(cdp);
  const observation = await observeTargetEvents(cdp, ['Network']);
  attach(cdp, 'worker');
  await Promise.all([overrideStarted.promise, networkStarted.promise]);
  // The override and Network.enable go out before the resume on the worker's own session, so
  // Chrome applies them before it runs; their answers are awaited after the release.
  await running.promise;
  const onWorker = cdp.sent
    .filter(call => call.sessionId === 'worker')
    .map(call => call.method);
  const resumeAt = onWorker.indexOf('Runtime.runIfWaitingForDebugger');
  for (const method of ['Network.setUserAgentOverride', 'Network.enable']) {
    const at = onWorker.indexOf(method);
    assert.ok(at !== -1 && at < resumeAt, String(onWorker));
  }
  override.resolve({});
  network.resolve({});
  await new Promise(setImmediate);
  assert.deepEqual(observation.coverage().targets[0].enabledDomains, [
    'Network',
  ]);
  await observation.stop();
  assert.equal(resumed(cdp).length, 1);
  assert.ok(
    !cdp.sent.some(
      call =>
        call.method === 'Target.setAutoAttach' &&
        call.params.autoAttach === false
    )
  );
  cdp.removeAllListeners();
});

test('failed preparation releases its paused target and detachment keeps cleanup on the owner', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'worker');
    return {};
  });
  const observation = await observeTargetEvents(cdp, [], async () => {
    throw Error('override failed');
  });
  assert.equal(resumed(cdp).length, 1);
  assert.match(observation.coverage().errors[0].error, /override failed/);
  cdp.emit('Target.detachedFromTarget', { sessionId: 'worker' });
  await observation.stop();
  assert.equal(resumed(cdp).length, 1);
});

test('a lease added while resume acknowledgement is pending still enables its requested domains', async () => {
  const resume = Promise.withResolvers();
  const resumeStarted = Promise.withResolvers();
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'worker');
    if (method === 'Runtime.runIfWaitingForDebugger') {
      resumeStarted.resolve();
      return resume.promise;
    }
    return {};
  });
  const first = observeTargetEvents(cdp, []);
  await resumeStarted.promise;
  const second = observeTargetEvents(cdp, ['Network']);
  resume.resolve({});
  const [one, two] = await Promise.all([first, second]);
  assert.equal(
    cdp.sent.filter(call => call.method === 'Network.enable').length,
    1
  );
  assert.deepEqual(two.coverage().targets[0].enabledDomains, ['Network']);
  assert.equal(resumed(cdp).length, 1);
  await one.stop();
  await two.stop();
});

test('failed worker overrides stay visible while the shared owner releases the worker', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.createTarget') return { targetId: 'probe' };
    if (method === 'Target.attachToTarget') return { sessionId: 'probe' };
    if (method === 'Runtime.evaluate' && sessionId === 'probe')
      return {
        result: {
          value: { userAgent: 'Chrome/155', platform: 'Linux', metadata: {} },
        },
      };
    if (method === 'Runtime.evaluate')
      return {
        result: {
          value: {
            width: 100,
            height: 100,
            screenWidth: 100,
            screenHeight: 100,
          },
        },
      };
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'worker');
    if (method === 'Network.setUserAgentOverride' && sessionId === 'worker')
      throw Error('override timeout');
    return {};
  });
  await applyStealthPatches(cdp);
  assert.equal(cdp.stealthChildFailures.length, 1);
  assert.match(cdp.stealthChildFailures[0].error, /override timeout/);
  assert.equal(resumed(cdp).length, 1);
  cdp.removeAllListeners();
});

test('an unacknowledged resume detaches the child through its owning parent session', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach) {
      if (!sessionId) attach(cdp, 'worker');
      if (sessionId === 'worker') attach(cdp, 'nested', 'worker', 'worker');
    }
    if (method === 'Runtime.runIfWaitingForDebugger' && sessionId === 'nested')
      throw Error('resume refused');
    return {};
  });
  const observation = await observeTargetEvents(cdp, []);
  const detach = cdp.sent.find(
    call => call.method === 'Target.detachFromTarget'
  );
  assert.deepEqual(detach?.params, { sessionId: 'nested' });
  assert.equal(detach.sessionId, 'worker');
  assert.equal(
    observation.coverage().targets.find(row => row.sessionId === 'nested')
      .detached,
    true
  );
  assert.equal(
    resumed(cdp).filter(call => call.sessionId === 'nested').length,
    1
  );
  await observation.stop();
});

test('concurrent leases await the same root attachment acknowledgement', async () => {
  const ready = Promise.withResolvers();
  const started = Promise.withResolvers();
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId) {
      started.resolve();
      return ready.promise;
    }
    return {};
  });
  const first = observeTargetEvents(cdp, []);
  await started.promise;
  const second = observeTargetEvents(cdp, ['Network']);
  const resolvedEarly = await Promise.race([
    second.then(() => true),
    new Promise(resolve => setImmediate(() => resolve(false))),
  ]);
  ready.resolve({});
  const observations = await Promise.all([first, second]);
  assert.equal(resolvedEarly, false);
  await Promise.all(observations.map(observation => observation.stop()));
});

test('copied controller references cannot widen an inline-frame or generic session scope', async () => {
  const cdp = fixture((method, params, sessionId) => {
    if (method === 'Target.setAutoAttach' && params.autoAttach && !sessionId)
      attach(cdp, 'sibling');
    return {};
  });
  const root = await observeTargetEvents(cdp, []);
  for (const targetInfo of [
    { ...cdp.targetInfo, frameId: 'inline' },
    { type: 'session', sessionId: 'selected-child' },
  ]) {
    const child = await observeTargetEvents(
      Object.assign({}, cdp, {
        on: cdp.on.bind(cdp),
        off: cdp.off.bind(cdp),
        targetInfo,
      }),
      ['Network']
    );
    assert.equal(child.coverage().targets.length, 0);
    assert.match(child.coverage().errors[0].error, /direct.*target/i);
    await child.stop();
  }
  assert.ok(!cdp.sent.some(call => call.method === 'Network.enable'));
  await root.stop();
});
