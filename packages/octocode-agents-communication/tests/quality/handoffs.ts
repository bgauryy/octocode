// Exercise independent stdio clients sharing one SQLite file. Timings are observations.
import assert from 'node:assert/strict';
import type { TestContext } from 'node:test';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { tempWorkspace } from '../helpers.ts';
import { connect } from '../mcp-client.ts';

export function distribution(values: number[]) {
  const sorted = values.toSorted((a, b) => a - b);
  const percentile = (q: number) => Number(sorted[Math.ceil(q * sorted.length) - 1].toFixed(2));
  return { p50: percentile(.5), p95: percentile(.95), p99: percentile(.99), max: percentile(1) };
}

export async function handoffs(t: TestContext, concurrency: number, rounds: number) {
  const workspace = tempWorkspace(t, 'paired load ', { real: true });
  const stages = { send: [], retrySend: [], read: [], reply: [], retryReply: [], readReply: [], acknowledge: [] } as Record<
    'send' | 'retrySend' | 'read' | 'reply' | 'retryReply' | 'readReply' | 'acknowledge', number[]>;
  async function measure<T>(stage: keyof typeof stages, run: () => Promise<T>) {
    const before = performance.now();
    const result = await run();
    stages[stage].push(performance.now() - before);
    return result;
  }
  const pairs = await Promise.all(Array.from({ length: concurrency }, async (_, index) => {
    const target = `worker-${index}`;
    const sender = await connect(t, workspace, `owner-${index}`);
    const worker = await connect(t, workspace, target);
    return { sender, worker, target };
  }));
  const delivery: number[] = [], roundTrip: number[] = [];
  const start = performance.now();
  await Promise.all(pairs.map(async ({ sender, worker, target }) => {
    const ids = new Set<number>();
    for (let i = 0; i < rounds; i++) {
      const key = `${target}-${i}`;
      const input = { to: target, contextId: key, parts: [{ text: key }], replyRequired: true, key, reasoning: 'Check handoff' };
      const sentAt = performance.now();
      const sent = await measure('send', () => sender.call('messages', 'send', input));
      assert.equal(sent.recipients, 1);
      assert.ok(!ids.has(sent.id));
      ids.add(sent.id);
      assert.deepEqual(await measure('retrySend', () => sender.call('messages', 'send', input)), sent);
      const requests = (await measure('read', () => worker.call('messages', 'read'))).items;
      delivery.push(performance.now() - sentAt);
      assert.equal(requests.length, 1);
      assert.equal(requests[0].id, sent.id);
      assert.deepEqual(requests[0].parts, input.parts);
      const final = { message: sent.id, outcome: 'completed', reply: [{ text: `checked ${key}` }] };
      const answer = await measure('reply', () => worker.call('messages', 'complete', final));
      assert.deepEqual(await measure('retryReply', () => worker.call('messages', 'complete', final)), answer);
      const replies = (await measure('readReply', () => sender.call('messages', 'read'))).items;
      assert.equal(replies.length, 1);
      assert.equal(replies[0].id, answer.id);
      assert.equal(replies[0].replyTo, sent.id);
      assert.equal(replies[0].contextId, key);
      assert.deepEqual(replies[0].parts, final.reply);
      await measure('acknowledge', () => sender.call('messages', 'complete', { message: answer.id }));
      roundTrip.push(performance.now() - sentAt);
    }
    for (const peer of [sender, worker]) assert.deepEqual((await peer.call('messages', 'read')).items, []);
  }));
  const elapsed = performance.now() - start;
  assert.equal(roundTrip.length, rounds * pairs.length);
  await Promise.all(pairs.flatMap(({ sender, worker }) => [sender.close(), worker.close()]));
  audit(workspace, 2 * roundTrip.length, 2 * roundTrip.length);
  return { platform: process.platform, arch: process.arch, node: process.version, pairs: pairs.length, rounds, completed: roundTrip.length,
    deliveryMs: distribution(delivery), roundTripMs: distribution(roundTrip), perSecond: Math.round(roundTrip.length * 1000 / elapsed),
    stageMs: Object.fromEntries(Object.entries(stages).map(([key, times]) => [key, distribution(times)])) };
}

export function audit(workspace: string, messages: number, deliveries: number) {
  const db = new DatabaseSync(join(workspace, 'communication.sqlite'), { readOnly: true });
  try {
    assert.equal(db.prepare('SELECT count(*) AS n FROM messages').get()?.n, messages);
    const totals = db.prepare('SELECT count(*) AS total, count(acknowledgedAt) AS handled FROM deliveries').get();
    assert.equal(totals?.total, deliveries);
    assert.equal(totals?.handled, deliveries);
    assert.equal(db.prepare('PRAGMA quick_check').get()?.quick_check, 'ok');
  } finally {
    db.close();
  }
}
