import test from 'node:test';
import assert from 'node:assert/strict';
import { scopedSession } from '../../dist/engine/cdp-checks/plan-scopes.mjs';

function connection() {
  const handlers = new Map();
  return {
    targetInfo: { type: 'page' },
    on(event, handler) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event).add(handler);
    },
    off(event, handler) {
      handlers.get(event)?.delete(handler);
    },
    count(event) {
      return handlers.get(event)?.size ?? 0;
    },
    emit(event, payload, sessionId) {
      return [...(handlers.get(event) ?? [])].map(handler =>
        handler(payload, { sessionId })
      );
    },
  };
}

const target = { targetId: 'child-target', type: 'worker' };
const events = ['Runtime.consoleAPICalled', 'Runtime.exceptionThrown'];

test('one callback registered for multiple event types is removed by its exact registration', () => {
  const cdp = connection();
  const child = scopedSession(cdp, target, 'child');
  const calls = [];
  const handler = payload => calls.push(payload);
  for (const event of events) child.on(event, handler);
  child.off('Runtime.unregisteredEvent', handler);
  assert.deepEqual(
    events.map(event => cdp.count(event)),
    [1, 1]
  );
  child.off(events[0], handler);
  assert.deepEqual(
    events.map(event => cdp.count(event)),
    [0, 1]
  );
  cdp.emit(events[0], 'removed', 'child');
  cdp.emit(events[1], 'retained', 'child');
  assert.deepEqual(calls, ['retained']);
  child.dispose();
  assert.deepEqual(
    events.map(event => cdp.count(event)),
    [0, 0]
  );
});

test('dispose releases every event registration for a reused callback', () => {
  const cdp = connection();
  const child = scopedSession(cdp, target, 'child');
  const handler = () => {};
  for (const event of events) child.on(event, handler);
  child.dispose();
  child.dispose();
  assert.deepEqual(
    events.map(event => cdp.count(event)),
    [0, 0]
  );
});

test('duplicate event-callback registrations retain the base connection Set semantics', () => {
  const cdp = connection();
  const child = scopedSession(cdp, target, 'child');
  let calls = 0;
  const handler = () => calls++;
  child.on(events[0], handler);
  child.on(events[0], handler);
  assert.equal(cdp.count(events[0]), 1);
  cdp.emit(events[0], null, 'child');
  assert.equal(calls, 1);
  child.off(events[0], handler);
  assert.equal(cdp.count(events[0]), 0);
  child.on(events[0], handler);
  child.dispose();
  assert.equal(cdp.count(events[0]), 0);
});

test('scopes isolate identical callbacks and preserve matching handlers asynchronous results', async () => {
  const cdp = connection();
  const first = scopedSession(cdp, target, 'first');
  const second = scopedSession(cdp, target, 'second');
  const result = Promise.resolve('acknowledged');
  const calls = [];
  const handler = (payload, meta) => {
    calls.push({ payload, sessionId: meta.sessionId });
    return result;
  };
  first.on(events[0], handler);
  second.on(events[0], handler);
  assert.deepEqual(cdp.emit(events[0], 'unrelated', 'other'), [
    undefined,
    undefined,
  ]);
  const responses = cdp.emit(events[0], 'first-value', 'first');
  assert.equal(responses[0], result);
  assert.equal(responses[1], undefined);
  assert.equal(await responses[0], 'acknowledged');
  first.dispose();
  assert.equal(cdp.count(events[0]), 1);
  assert.equal(cdp.emit(events[0], 'second-value', 'second')[0], result);
  assert.deepEqual(calls, [
    { payload: 'first-value', sessionId: 'first' },
    { payload: 'second-value', sessionId: 'second' },
  ]);
  second.dispose();
  assert.equal(cdp.count(events[0]), 0);
});
