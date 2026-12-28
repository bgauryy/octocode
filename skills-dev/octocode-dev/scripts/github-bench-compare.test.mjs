import assert from 'node:assert/strict';
import { test } from 'node:test';
import { compareSessions } from '../../../packages/octocode-benchmark/scripts/compare.mjs';

function session() {
  return {
    id: '--session',
    model: 'model',
    role: 'v20',
    completed: true,
    exit: 0,
    startupMs: 5,
    wallMs: 65,
    turns: ['Q1', 'Q2'].map(id => ({
      id,
      wallMs: 30,
      requests: [
        { input: 12, cached: 10, output: 2 },
        { input: 8, cached: 3, output: 1 },
      ],
      input: 20,
      cached: 13,
      uncached: 7,
      output: 3,
      firstInput: 12,
      firstCached: 10,
      firstFresh: 2,
      laterFresh: 5,
      compactions: 0,
      actions: [{ bytes: 9, command: 'private' }],
    })),
  };
}

test('pair opening and later costs, counting startup only once', () => {
  const before = session();
  const after = session();
  after.startupMs += 1;
  after.wallMs += 6;
  const turn = after.turns[1];
  turn.wallMs += 5;
  turn.actions.push({ bytes: 10 });
  turn.requests.reverse();
  Object.assign(turn, {
    firstInput: 8,
    firstCached: 3,
    firstFresh: 5,
    laterFresh: 2,
  });
  const report = compareSessions(before, after);
  assert.equal(report.questionTextVerified, false);
  assert.equal(report.delta.wallMs, 6);
  assert.equal(report.delta.startupMs, 1);
  assert.equal(report.delta.actions, 1);
  assert.equal(report.delta.bytes, 10);
  assert.equal(report.delta.uncached, 0);
  assert.equal(report.before.uncached, 14);
  assert.equal(report.turns[1].firstFresh, 3);
  assert.equal(report.turns[1].laterFresh, -3);
  assert.equal(report.turns[1].wallMs, 5);
  assert.equal(JSON.stringify(report).includes('private'), false);
  before.questionsSha256 = after.questionsSha256 = 'a'.repeat(64);
  assert.equal(compareSessions(before, after).questionTextVerified, true);
  after.questionsSha256 = 'b'.repeat(64);
  assert.throws(() => compareSessions(before, after), /ordered questions/);
});

test('refuse incomplete or mismatched cohorts and inconsistent measurements', () => {
  for (const change of [
    s => (s.completed = false),
    s => (s.exit = 1),
    s => (s.model = 'another'),
    s => (s.questionsSha256 = 'b'.repeat(64)),
    s => s.turns.reverse(),
    s => s.turns.pop(),
    s => s.turns[0].uncached++,
    s => s.turns[0].requests[1].cached++,
    s => s.turns[0].laterFresh++,
    s => (s.turns[0].wallMs = null),
    s => (s.turns[0].actions[0].bytes = -1),
  ]) {
    const candidate = session();
    change(candidate);
    assert.throws(
      () => compareSessions(session(), candidate),
      Error,
      String(change)
    );
  }
  const invalid = session();
  invalid.turns[1].id = invalid.turns[0].id;
  assert.throws(() => compareSessions(invalid, invalid));
});

test('track session provenance and distinguish delivered bytes from measured tool payload', () => {
  const before = session();
  const after = session();
  before.nativeSha256 = 'a'.repeat(64);
  after.nativeSha256 = 'b'.repeat(64);
  for (const turn of after.turns) {
    Object.assign(turn.actions[0], { deliveredBytes: 4, trimmed: true });
  }
  const report = compareSessions(before, after);
  assert.equal(report.before.input, 40);
  assert.equal(report.after.cached, 26);
  assert.equal(report.after.bytes, 18);
  assert.equal(report.after.deliveredBytes, 8);
  assert.equal(report.after.trimmed, 2);
  assert.equal(report.before.deliveredBytes, null);
  assert.equal(report.delta.deliveredBytes, null);
  assert.equal(report.builds.before, before.nativeSha256);
  assert.equal(report.builds.after, after.nativeSha256);
  after.nativeSha256 = 'not a hash';
  assert.throws(() => compareSessions(before, after));
});
