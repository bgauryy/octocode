import assert from 'node:assert/strict';
import { test } from 'node:test';
import { trio } from './store-support.ts';

test('retained message bodies cannot be deleted through SQL', async t => {
  const f = await trio(t);
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ data: { evidence: null, values: [false, 0, ''] } }], key: 'retained' });
  const before = await f.call(f.bob, 'fetch', { type: 'message' });
  assert.throws(() => f.store.db.run('DELETE FROM messages WHERE id=?', [sent.id]), /retain|immutable/i);
  assert.deepEqual(await f.call(f.bob, 'fetch', { type: 'message' }), before);
  assert.equal((await f.inbox(f.bob))[0].id, sent.id);
});

test('recipient snapshots cannot be deleted after acknowledgement', async t => {
  const f = await trio(t);
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Retained history' }] });
  await f.call(f.bob, 'complete', { message: sent.id });
  const before = await f.call(f.bob, 'fetch', { type: 'message' });
  assert.throws(() => f.store.db.run('DELETE FROM deliveries WHERE message=? AND recipient=?', [sent.id, f.bob]), /retain|immutable/i);
  assert.deepEqual(await f.call(f.bob, 'fetch', { type: 'message' }), before);
});

test('submitted receipts cannot be deleted to make a message dispatchable again', async t => {
  const f = await trio(t);
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Submit once' }] });
  const staged = f.store.stage(f.bob, 'raw');
  assert.equal(staged[0].id, sent.id);
  f.store.finishDispatch(f.bob, staged);
  assert.throws(() => f.store.db.run('DELETE FROM dispatches WHERE message=? AND recipient=?', [sent.id, f.bob]), /retain|immutable/i);
  assert.equal(f.store.stage(f.bob, 'raw').length, 0);
});

test('acknowledgements cannot be cleared or rewritten but identical completions remain idempotent', async t => {
  const f = await trio(t);
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Handle once' }] });
  await f.call(f.bob, 'complete', { message: sent.id });
  const at = f.store.db.integer('SELECT acknowledgedAt FROM deliveries WHERE message=? AND recipient=?', [sent.id, f.bob]);
  for (const changed of [null, at + 1]) {
    assert.throws(() => f.store.db.run('UPDATE deliveries SET acknowledgedAt=? WHERE message=? AND recipient=?', [changed, sent.id, f.bob]), /acknowledgement.*immutable/i);
  }
  await f.call(f.bob, 'complete', { message: sent.id });
  assert.equal(f.store.db.integer('SELECT acknowledgedAt FROM deliveries WHERE message=? AND recipient=?', [sent.id, f.bob]), at);
  assert.equal((await f.inbox(f.bob)).length, 0);
});

test('SQL replacement cannot rewrite a message without recipients or reuse its key', async t => {
  const f = await trio(t);
  const input = { topic: 'no-subscribers', parts: [{ text: 'Original evidence' }], key: 'empty-fanout' };
  const sent = await f.call(f.alice, 'send_message', input);
  assert.equal(sent.recipients, 0);
  for (const id of [sent.id, null]) {
    assert.throws(() => f.store.db.run('INSERT OR REPLACE INTO messages(id,sender,target,topic,parts,key,expiresAt,reasoning) VALUES(?,?,?,?,?,?,?,?)',
      [id, f.alice, input.topic, input.topic, '[{"text":"Replaced evidence"}]', input.key, Date.now(), 'Verify retained message identity']), /retain|immutable|UNIQUE/i);
  }
  assert.equal((await f.call(f.alice, 'send_message', input)).id, sent.id);
});

test('SQL replacement cannot clear a delivery acknowledgement or replace a submitted receipt', async t => {
  const f = await trio(t);
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Retain handling and receipt' }] });
  const staged = f.store.stage(f.bob, 'raw');
  f.store.finishDispatch(f.bob, staged);
  await f.call(f.bob, 'complete', { message: sent.id });
  assert.throws(() => f.store.db.run('INSERT OR REPLACE INTO deliveries(message,recipient) VALUES(?,?)', [sent.id, f.bob]), /retain|immutable/i);
  assert.throws(() => f.store.db.run("INSERT OR REPLACE INTO dispatches(message,recipient,token,transport,state,attemptedAt) VALUES(?,?,?,'raw','staged',?)",
    [sent.id, f.bob, 'replacement', Date.now()]), /ready|immutable/i);
  assert.equal((await f.inbox(f.bob)).length, 0);
  assert.equal(f.store.stage(f.bob, 'raw').length, 0);
});

test('submitted receipts cannot transition back to staged, uncertain or ready', async t => {
  const f = await trio(t);
  await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Keep accepted submission terminal' }] });
  const staged = f.store.stage(f.bob, 'raw');
  f.store.finishDispatch(f.bob, staged);
  const before = f.store.db.get('SELECT * FROM dispatches');
  for (const state of ['staged', 'uncertain', 'ready']) {
    assert.throws(() => f.store.db.run('UPDATE dispatches SET state=?', [state]), /submitted.*immutable/i);
  }
  f.store.finishDispatch(f.bob, staged);
  assert.deepEqual(f.store.db.get('SELECT * FROM dispatches'), before);
});

test('SQL replacement cannot rewrite append-only record payloads by ID or retry key', async t => {
  const f = await trio(t);
  const input = { type: 'event', data: { name: 'Original evidence', values: [null, false, 0, ''] }, key: 'retained-record' };
  const saved = await f.call(f.alice, 'record', input);
  for (const id of [saved.recordId, null]) {
    assert.throws(() => f.store.db.run('INSERT OR REPLACE INTO records(id,path,"from",type,timestamp,data,key) VALUES(?,?,?,?,?,?,?)',
      [id, f.workspace, f.alice, input.type, Date.now(), '{"name":"Replaced evidence"}', input.key]), /append-only|UNIQUE/i);
  }
  assert.deepEqual(await f.call(f.alice, 'record', input), saved);
});
