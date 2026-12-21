// Independent teams use real stdio servers and contend on one workspace database.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { test, type TestContext } from 'node:test';
import { parseArgs } from 'node:util';
import type { Intent, Outcome } from '../../src/runtime/catalog-types.generated.ts';
import { tempWorkspace } from '../helpers.ts';
import { connect } from '../mcp-client.ts';
import type { JsonRecord } from '../json-record.ts';
import { audit, distribution } from './handoffs.ts';

const { values } = parseArgs({ options: {
  teams: { type: 'string' }, rounds: { type: 'string' }, report: { type: 'string' },
} });
const teams = Number(values.teams), rounds = Number(values.rounds);
for (const [key, value] of Object.entries({ teams, rounds })) {
  assert.ok(Number.isSafeInteger(value) && value > 0, `Expected a positive integer for --${key}`);
}
const guide = readFileSync(new URL('../../docs/COMMUNICATION_FLOWS.md', import.meta.url), 'utf8');
const names = [...guide.matchAll(/^\| (\d+)\. ([^|]+) \|/gm)].map(([, number, name], i) => {
  assert.equal(Number(number), i + 1);
  return name;
});

async function team(t: TestContext, workspace: string, index: number) {
  const topic = `team-${index}`;
  async function open(role: string, session?: string) {
    const name = `${role}-${index}`;
    const client = await connect(t, workspace, name, { selection: 'editing', session });
    return { name, ...client };
  }
  const owner = await open('owner'), reviewer = await open('reviewer'), second = await open('second');
  for (const peer of [reviewer, second]) await peer.call('agents', 'subscribe', { topics: [topic] });
  type Peer = typeof owner;
  let borrowed: Peer | undefined;
  const ids = new Set<number>();
  let deliveries = 0;
  function count(id: number, recipients: number) {
    assert.ok(Number.isSafeInteger(id) && !ids.has(id), 'Expected a fresh message ID');
    ids.add(id);
    deliveries += recipients;
  }
  const pending = async (peer: Peer): Promise<JsonRecord[]> => (await peer.call('messages', 'read')).items;
  async function empty() {
    for (const peer of [owner, reviewer, second]) assert.deepEqual(await pending(peer), [], peer.name);
  }
  let contextId = '';
  async function receive(peer: Peer, id: number, from: Peer, parts: object[]) {
    const { items } = await peer.call('messages', 'read', { message: id });
    assert.equal(items.length, 1);
    const [item] = items;
    assert.equal(item.id, id);
    assert.equal(item.senderName, from.name);
    assert.equal(item.contextId, contextId);
    assert.deepEqual(item.parts, parts);
    return item;
  }
  async function send(from: Peer, to: Peer | string, intent: Intent, text: string, replyRequired = false) {
    const parts = [{ intent, text }];
    const recipients = typeof to === 'string' ? (to === topic ? [reviewer, second] : []) : [to];
    const input = { ...(typeof to === 'string' ? { topic: to } : { to: to.name }),
      contextId, key: `${contextId}-${ids.size}`, reasoning: 'Coordinate release review', parts, replyRequired,
      ...(intent === 'alert' ? { wake: 'action' } : {}) };
    const receipt = await from.call('messages', 'send', input);
    assert.equal(receipt.recipients, recipients.length);
    count(receipt.id, recipients.length);
    for (const peer of recipients) {
      const item = await receive(peer, receipt.id, from, parts);
      assert.equal(item.replyRequired, replyRequired);
      assert.equal(item.wake, input.wake ?? (replyRequired ? 'action' : 'passive'));
      assert.equal(item.topic, typeof to === 'string' ? to : undefined);
      if (!replyRequired) await peer.call('messages', 'complete', { message: receipt.id });
    }
    return { from, input, receipt, id: receipt.id as number };
  }
  type Mail = Awaited<ReturnType<typeof send>>;
  async function finish(peer: Peer, job: Mail, text: string, outcome: Outcome = 'completed', intent: Intent = 'answer') {
    const reply = [{ intent, text }];
    const final = { message: job.id, outcome, reply };
    const receipt = await peer.call('messages', 'complete', final);
    count(receipt.id, 1);
    const item = await receive(job.from, receipt.id, peer, reply);
    assert.equal(item.replyTo, job.id);
    assert.equal(item.replyRequired, false);
    assert.equal(item.outcome, outcome);
    await job.from.call('messages', 'complete', { message: receipt.id });
    return { final, receipt, item };
  }
  async function request(text: string) {
    return send(owner, reviewer, 'request', text, true);
  }
  async function history(peer: Peer, after: number, message: number) {
    const rows: JsonRecord[] = [];
    let input: JsonRecord | undefined = { type: 'message', after, where: { messageId: message } };
    while (input) {
      const page = await peer.call('records', 'read', input);
      rows.push(...page.items);
      input = page.next?.input;
    }
    assert.equal(rows.length, 1);
    assert.equal(rows[0].data.messageId, message);
    return rows[0].data;
  }
  const checkpoint = async () => (await owner.call('records', 'write', {
    type: 'checkpoint', data: { goal: contextId, done: ['Bound'], next: 'Verify delivery' },
  })).recordId;
  const flows = {
    'Routine work': empty,
    'Individual FYI': () => send(owner, reviewer, 'notice', 'Staging ready'),
    'Team update': () => send(owner, topic, 'notice', 'Build ready'),
    'Available capacity': async () => {
      await send(reviewer, owner, 'offer', 'Available for one review');
      await finish(reviewer, await request('Take the API review?'), 'Accepted');
    },
    'Scoped assignment': async () => finish(reviewer, await request('Check API removals'), 'src/api.ts removed parseV1 at 129', 'completed', 'evidence'),
    'Small factual question': async () => finish(reviewer, await send(owner, reviewer, 'question', 'Baseline?', true), '128'),
    Clarification: async () => {
      const job = await request('Compare exports');
      await finish(owner, await send(reviewer, owner, 'question', 'Which revision?', true), '129');
      assert.deepEqual((await pending(reviewer)).map(item => item.id), [job.id]);
      await finish(reviewer, job, 'One removal at 129');
    },
    Progress: async () => {
      const job = await request('Check both platforms');
      await send(reviewer, owner, 'progress', 'Linux passed');
      assert.deepEqual((await pending(reviewer)).map(item => item.id), [job.id]);
      await finish(reviewer, job, 'Both passed');
    },
    'Blocked work': async () => {
      const job = await request('Compare API');
      await send(reviewer, owner, 'blocker', 'Need baseline');
      await send(owner, reviewer, 'answer', 'Use 128');
      await finish(reviewer, job, 'One removal since 128');
    },
    'Urgent risk': () => send(reviewer, owner, 'alert', 'Runner lost in job 624'),
    Proposal: async () => finish(owner, await send(reviewer, owner, 'proposal', 'Parallel reviews save time. Approve?', true), 'Approved', 'completed', 'decision'),
    Dissent: async () => {
      await send(reviewer, owner, 'challenge', 'Both changes edit api.ts');
      await send(owner, reviewer, 'decision', 'Serialize edits');
    },
    Decision: () => send(owner, topic, 'decision', 'Keep v1 pending migration'),
    Correction: async () => {
      const old = await send(owner, topic, 'notice', 'Baseline 127');
      await send(owner, topic, 'correction', `Replace ${owner.name} #${old.id} with baseline 128`);
    },
    'Transfer of work': async () => finish(reviewer, await send(owner, reviewer, 'handoff', 'Own remaining migration note?', true), 'I own the note'),
    'File conflict': async () => {
      const paths = [{ path: `src/${topic}.ts` }];
      const acquire = async (peer: Peer) => {
        const result = await peer.call('leases', 'acquire', { paths, reasoning: 'Edit API' });
        assert.equal(result.ok, true);
        return result.leases[0].id;
      };
      const held = await acquire(owner);
      assert.equal((await reviewer.call('leases', 'check', { paths })).ok, false);
      const transfer = await send(reviewer, owner, 'request', 'Release API file?', true);
      assert.equal((await owner.call('leases', 'release', { leaseId: held })).released, true);
      await finish(owner, transfer, 'Released');
      const next = await acquire(reviewer);
      const check = await reviewer.call('leases', 'check', { paths });
      assert.equal(check.ok, true);
      assert.equal(check.checks[0].lease.id, next);
      assert.equal((await reviewer.call('leases', 'release', { leaseId: next })).released, true);
    },
    'Independent review': async () => {
      const first = await request('Check exports independently');
      const other = await send(owner, second, 'request', 'Check exports independently', true);
      await finish(reviewer, first, 'Removed parseV1', 'completed', 'evidence');
      await finish(second, other, 'parseV1 absent', 'completed', 'evidence');
      await send(owner, topic, 'summary', 'Both confirm removal');
    },
    'Group decision': async () => {
      const poll = await send(owner, topic, 'question', 'Retain v1 if unanimous?', true);
      const a = await finish(reviewer, poll, 'Yes');
      const b = await finish(second, poll, 'Yes');
      assert.notEqual(a.item.sender, b.item.sender);
      await send(owner, topic, 'decision', 'Unanimous, retain v1');
    },
    'Failed work': async () => finish(reviewer, await request('Build'), 'Build timed out after compile', 'failed'),
    'Out of scope': async () => finish(reviewer, await request('Publish'), 'Read-only scope', 'rejected'),
    Cancellation: async () => finish(reviewer, await request('Run CI'), 'Owner stopped CI after lint', 'canceled'),
    'Nobody listening': async () => {
      const missed = await send(owner, `empty-${index}`, 'question', 'Anyone available?', true);
      assert.equal(missed.receipt.recipients, 0);
      await finish(reviewer, await send(owner, reviewer, 'question', 'Available?', true), 'Yes');
    },
    'Uncertain send': async () => {
      const after = await checkpoint();
      const job = await request('Audit API');
      assert.deepEqual((await history(owner, after, job.id)).parts, job.input.parts);
      assert.deepEqual(await owner.call('messages', 'send', job.input), job.receipt);
      assert.deepEqual((await pending(reviewer)).map(item => item.id), [job.id]);
      await finish(reviewer, job, 'Audit passed');
    },
    'Recovery after restart': async () => {
      const after = await checkpoint();
      const done = await finish(reviewer, await request('Build once'), 'Built');
      const job = await request('Check artifact');
      // The managed host retains presence while a borrowed MCP connection restarts.
      const before = borrowed ?? await open('reviewer', done.item.sender);
      assert.deepEqual((await pending(before)).map(item => item.id), [job.id]);
      await before.close();
      const restored = await open('reviewer', done.item.sender);
      borrowed = restored;
      assert.deepEqual((await pending(restored)).map(item => item.id), [job.id]);
      const prior = await history(restored, after, done.receipt.id);
      assert.equal(prior.replyTo, done.final.message);
      assert.equal(prior.outcome, done.final.outcome);
      await finish(restored, job, 'Artifact checked');
    },
  };
  assert.deepEqual(Object.keys(flows), names, 'Exercise every documented flow in order');
  const samples = Object.entries(flows).map(([name, run]) => ({ name, run, times: [] as number[] }));
  for (let round = 0; round < rounds; round++) {
    for (const [position, flow] of samples.entries()) {
      contextId = `${topic}-${round}-${position}`;
      const started = performance.now();
      try {
        await flow.run();
        flow.times.push(performance.now() - started);
      } catch (cause) {
        throw new Error(`${flow.name} (${contextId})`, { cause });
      }
    }
    await empty();
  }
  await borrowed?.close();
  await Promise.all([owner.close(), reviewer.close(), second.close()]);
  return { ids, deliveries, times: samples.map(sample => sample.times) };
}

test('all documented communication flows under shared database load', async t => {
  const workspace = tempWorkspace(t, 'communication flows ', { real: true });
  const started = performance.now();
  const results = await Promise.all(Array.from({ length: teams }, (_, index) => team(t, workspace, index)));
  const elapsedMs = Math.round(performance.now() - started);
  const messages = results.reduce((sum, result) => sum + result.ids.size, 0);
  const deliveries = results.reduce((sum, result) => sum + result.deliveries, 0);
  assert.equal(new Set(results.flatMap(result => [...result.ids])).size, messages);
  audit(workspace, messages, deliveries);
  const flows = names.map((name, position) => {
    const times = results.flatMap(result => result.times[position]);
    assert.equal(times.length, teams * rounds);
    return { name, completed: times.length, ms: distribution(times) };
  });
  const report = { platform: process.platform, arch: process.arch, node: process.version, teams, rounds,
    completed: teams * rounds * names.length, messages, deliveries, elapsedMs, flows };
  t.diagnostic(JSON.stringify(report));
  if (values.report) writeFileSync(values.report, `${JSON.stringify(report, null, 2)}\n`, { flag: 'wx' });
});
