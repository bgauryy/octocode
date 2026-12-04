import { test } from 'node:test';
import assert from 'node:assert/strict';
import { simulateMailbox } from '../src/mailbox.mjs';

test('storage advances independently of a busy worker, with retry deduplication', () => {
  const run = simulateMailbox({
    workers: 1,
    jobs: [
      { id: 'first', worker: 0, at: 0, duration: 5000 },
      { id: 'next', worker: 0, at: 100, duration: 10 },
      { id: 'next', worker: 0, at: 200, duration: 10 },
    ],
  });
  assert.deepEqual(
    run.events
      .filter(event => event.id === 'next')
      .map(event => [event.at, event.kind]),
    [
      [100, 'persisted'],
      [200, 'duplicate'],
      [5000, 'offered'],
      [5000, 'context-seen'],
      [5010, 'effect-committed'],
      [5010, 'acknowledged'],
      [5010, 'accepted'],
    ]
  );
});

test('worker loss retries before effects and queued work can expire', () => {
  const run = simulateMailbox({
    workers: 1,
    outages: [{ worker: 0, from: 5, until: 20 }],
    jobs: [
      { id: 'retry', worker: 0, at: 0, duration: 10 },
      { id: 'expires', worker: 0, at: 6, duration: 1, ttl: 3 },
    ],
  });
  assert.equal(
    run.events.filter(event => event.kind === 'effect-committed').length,
    1
  );
  assert.ok(
    run.events.some(event => event.kind === 'interrupted-before-effect')
  );
  assert.equal(run.expired, 1);
  assert.equal(run.drainedAt, 30);
});

test('a lost acknowledgement delays acceptance without rerunning the effect', () => {
  const job = { id: 'j', worker: 0, at: 0, duration: 5, ackDelay: 20 };
  const run = simulateMailbox({ workers: 1, jobs: [job, { ...job, at: 10 }] });
  assert.equal(run.events.filter(e => e.kind === 'effect-committed').length, 1);
  assert.equal(run.drainedAt, 25);
});

test('cancellation drains an in-flight job at the operation boundary', () => {
  const run = simulateMailbox({
    workers: 1,
    jobs: [{ id: 'j', worker: 0, at: 0, duration: 10, cancelAt: 3 }],
  });
  assert.equal(run.accepted, 0);
  assert.equal(run.cancelled, 1);
  assert.equal(run.drainedAt, 10);
});

test('an interrupted attempt occupies its worker until the outage and expiry settles after the attempt', () => {
  const run = simulateMailbox({
    workers: 1,
    outages: [{ worker: 0, from: 5, until: 20 }],
    jobs: [
      { id: 'first', at: 0, worker: 0, duration: 10, ttl: 3 },
      { id: 'next', at: 0, worker: 0, duration: 1 },
    ],
  });
  assert.deepEqual(
    run.events
      .filter(e => e.id === 'first')
      .slice(-2)
      .map(e => [e.at, e.kind]),
    [
      [5, 'interrupted-before-effect'],
      [5, 'expired'],
    ]
  );
  assert.equal(
    run.events.find(e => e.id === 'next' && e.kind === 'offered').at,
    20
  );
});

test('cancellation during an attempt drains at an earlier worker crash', () => {
  const run = simulateMailbox({
    workers: 1,
    outages: [{ worker: 0, from: 5, until: 20 }],
    jobs: [{ id: 'job', at: 0, worker: 0, duration: 10, cancelAt: 3 }],
  });
  assert.equal(run.cancelled, 1);
  assert.equal(run.drainedAt, 5);
  assert.equal(run.accepted, 0);
});
