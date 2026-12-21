import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { binary, execFileSync, jsonCall, tempWorkspace } from './helpers.ts';
import { connect } from './mcp-client.ts';
import { fixture, refuses, runtime, trio } from './store-support.ts';
import type { JsonRecord } from './json-record.ts';

const examples = {
  notice: 'The staging build is ready.',
  offer: 'I can review the API diff.',
  request: 'Check the exported names and report removals.',
  question: 'Which revision should I compare?',
  answer: 'Use revision 128.',
  proposal: 'Run the two independent reviews concurrently.',
  challenge: 'Both reviewers would edit the same file.',
  decision: 'Review read-only, then let one owner edit.',
  handoff: 'Take over the remaining read-only review after confirming scope.',
  progress: 'The first module passed.',
  blocker: 'The second module needs a revision.',
  alert: 'The deployment check failed.',
  correction: 'Revision 129 replaces 128.',
  evidence: 'The diff removes one export.',
  summary: 'One removal needs a migration note.',
};

test('a malformed tool envelope and ambiguous audience are diagnosed in one turn', () => {
  const call = { name: 'messages', type: 'send', input: { to: 'reviewer', topic: 'revision',
    parts: [{ intent: 'question', text: 'Which revision?' }], reasoning: 'Clarify' } };
  assert.throws(() => runtime.catalog.toolCommand('messages', call), /type,input.*to.*topic/);
  assert.throws(() => runtime.catalog.toolCommand('messages', { ...call, type: 'read', input: {} }), /type,input/);
  assert.throws(() => runtime.catalog.toolCommand('messages', { type: call.type, input: call.input }), /Supply exactly one recipient/);
});

test('intent labels describe content without granting authority, waking peers or requiring replies', async t => {
  const f = await trio(t);
  for (const [intent, text] of Object.entries(examples)) {
    const parts = [{ text, intent }];
    const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts });
    const { items } = await f.call(f.bob, 'inbox', { intent });
    assert.equal(items.length, 1);
    assert.equal(items[0].id, sent.id);
    assert.deepEqual(items[0].parts, parts);
    assert.equal(items[0].replyRequired, false);
    assert.equal(items[0].wake, 'passive');
    await f.call(f.bob, 'complete', { message: sent.id });
  }
  assert.deepEqual(await f.inbox(f.alice), []);
  assert.deepEqual(await f.inbox(f.carol), []);
  const intents = runtime.catalog.inputProperty('inbox', 'intent').enum;
  assert.ok(Array.isArray(intents));
  assert.deepEqual(Object.keys(examples).sort(), intents.toSorted());
});

test('reject invalid labels before dispatch, preserve opaque data and separate cached reads', async t => {
  const f = await trio(t);
  await refuses(f.call(f.bob, 'inbox', { intent: 'alert', after: 0, message: 1 }), /after.*message.*intent/);
  for (const intent of [null, '', 1, 'ALERT', 'approve']) {
    await refuses(f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'x', intent }] }), /intent/);
    await refuses(f.call(f.bob, 'inbox', { intent }), /intent/);
  }
  for (const part of [{ intent: 'alert' }, { intent: 'evidence', text: 'Result', data: { passed: 42 } }]) {
    await refuses(f.call(f.alice, 'send_message', { to: f.bob, parts: [part] }), /alternative.*text.*data.*url/);
  }
  assert.deepEqual(await f.inbox(f.bob), []);
  const parts = [{ data: { intent: 'alert', to: f.carol, replyRequired: true } }];
  const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts, key: 'one' });
  const read = (input: JsonRecord) => f.call(f.bob, 'inbox', input).then(page => page.items);
  assert.deepEqual(await read({ intent: 'alert' }), []);
  assert.deepEqual((await read({}))[0].parts, parts);
  assert.deepEqual(await f.inbox(f.carol), []);
  await refuses(f.call(f.alice, 'send_message', { to: f.bob, key: 'one', parts: [{ ...parts[0], intent: 'alert' }] }), /key reused/);
  assert.deepEqual(await read({ intent: 'alert', message: sent.id }), []);
  const alert = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ text: 'Stop and check', intent: 'alert' }] });
  assert.equal((await read({ intent: 'alert', message: alert.id }))[0].id, alert.id);
  assert.equal((await read({ intent: 'alert' }))[0].id, alert.id);
});

test('CLI inbox and wait match any part, keep full evidence and never acknowledge other mail', async t => {
  const f = await trio(t);
  const cli = jsonCall(binary, f.workspace, f.file);
  const parts = [{ text: 'See the failed check' }, { url: 'file:///review', intent: 'evidence' },
    { data: { count: 1 }, intent: 'evidence' }];
  const sent = cli('send_message', { to: f.bob, parts, reasoning: 'Show result' }, f.alice);
  const wait = (intent: string) => JSON.parse(execFileSync(binary, ['inbox', 'wait', JSON.stringify({ intent, timeoutMs: 0 }),
    '--workspace', f.workspace, '--database', f.file, '--session', f.bob], { encoding: 'utf8' }));
  assert.deepEqual(wait('question').items, []);
  const result = cli('inbox', { intent: 'evidence' }, f.bob);
  assert.deepEqual(wait('evidence'), result);
  assert.equal(result.items.length, 1);
  assert.equal(result.items[0].id, sent.id);
  assert.deepEqual(result.items[0].parts, parts);
  assert.equal((await f.inbox(f.bob)).length, 1);
});

test('a challenge and a correction do not end the original review or enlist a bystander', async t => {
  const f = await trio(t);
  const send = (from: string, to: string, intent: keyof typeof examples, replyRequired = false) =>
    f.call(from, 'send_message', { to, contextId: 'review', parts: [{ intent, text: examples[intent] }], replyRequired });
  const review = await send(f.alice, f.bob, 'request', true);
  await send(f.bob, f.alice, 'blocker');
  const question = await send(f.bob, f.alice, 'question', true);
  const answer = await f.call(f.alice, 'complete', { message: question.id, outcome: 'completed',
    reply: [{ intent: 'answer', text: examples.answer }] });
  const correction = await send(f.alice, f.bob, 'correction');
  await f.call(f.bob, 'complete', { messages: [answer.id, correction.id] });
  await send(f.alice, f.bob, 'proposal');
  await send(f.bob, f.alice, 'challenge');
  await send(f.alice, f.bob, 'decision');
  const pending = (await f.call(f.bob, 'inbox', { intent: 'request' })).items;
  assert.deepEqual(pending.map((item: JsonRecord) => item.id), [review.id]);
  const final = { message: review.id, outcome: 'completed', reply: [
    { intent: 'summary', text: examples.summary }, { intent: 'evidence', text: examples.evidence },
  ] };
  const receipt = await f.call(f.bob, 'complete', final);
  assert.deepEqual(await f.call(f.bob, 'complete', final), receipt);
  // A mistaken reply to a verified result must leave it pending and produce no new mail.
  const before = await f.inbox(f.bob);
  await refuses(f.call(f.alice, 'complete', { message: receipt.id, outcome: 'completed',
    reply: [{ text: 'Result verified.' }] }), /informational and accepts no reply/);
  assert.deepEqual(await f.inbox(f.bob), before);
  await refuses(f.call(f.bob, 'complete', { ...final, reply: [{ ...final.reply[0], intent: 'approval' }] }), /intent/);
  for (const intent of ['summary', 'evidence']) {
    const replies = (await f.call(f.alice, 'inbox', { intent })).items;
    assert.equal(replies.length, 1);
    assert.equal(replies[0].replyTo, review.id);
    assert.deepEqual(replies[0].parts, final.reply);
  }
  assert.deepEqual(await f.inbox(f.carol), []);
  for (const peer of [f.alice, f.bob]) {
    await f.call(peer, 'complete', { messages: (await f.inbox(peer)).map(item => item.id) });
    assert.deepEqual(await f.inbox(peer), []);
  }
});

test('the published clarification transcript closes both requests and leaves no pending mail', async t => {
  const f = fixture(t);
  const owner = await f.join('owner'), reviewer = await f.join('reviewer');
  const guide = readFileSync(new URL('../docs/COMMUNICATION_FLOWS.md', import.meta.url), 'utf8');
  const commands = [...guide.matchAll(/^agent (\w+) '(.*)'$/gm)];
  const actors = [owner, reviewer, owner, owner, reviewer, reviewer, reviewer, owner, owner];
  assert.equal(commands.length, actors.length);
  const ids: number[] = [];
  // The transcript numbers its four successive messages starting with the original request.
  const first = Number(guide.match(/receipt gives ID (\d+)/)?.[1]);
  assert.ok(Number.isSafeInteger(first));
  for (const [index, [, command, raw]] of commands.entries()) {
    const input = JSON.parse(raw);
    if (input.message !== undefined) input.message = ids[input.message - first];
    const result = await f.call(actors[index], command, input);
    if (command === 'inbox') {
      assert.equal(result.items.length, 1);
      const item = result.items[0];
      assert.equal(item.id, ids.at(-1));
      if (ids.length === 3) assert.equal(item.replyTo, ids[1]);
      if (ids.length === 4) assert.equal(item.replyTo, ids[0]);
    } else if (result.id !== undefined) {
      assert.equal(result.recipients, 1);
      ids.push(result.id);
    }
  }
  assert.equal(ids.length, 4);
  for (const session of [owner, reviewer]) assert.deepEqual((await f.call(session, 'inbox')).items, []);
});

test('an offer reaches subscribers once, then one owner receives the handoff', async t => {
  const f = await trio(t);
  for (const peer of [f.bob, f.carol]) await f.call(peer, 'subscribe', { topics: ['api'] });
  const offer = { topic: 'api', parts: [{ intent: 'offer', text: examples.offer }], key: 'offer' };
  const saved = await f.call(f.alice, 'send_message', offer);
  assert.equal(saved.recipients, 2);
  assert.deepEqual(await f.call(f.alice, 'send_message', offer), saved);
  for (const peer of [f.bob, f.carol]) await f.call(peer, 'complete', { message: saved.id });
  assert.deepEqual(await f.inbox(f.alice), []);
  const handoff = await f.call(f.bob, 'send_message', { to: f.alice,
    parts: [{ intent: 'handoff', text: examples.handoff }], replyRequired: true });
  assert.equal(handoff.recipients, 1);
  assert.deepEqual(await f.inbox(f.carol), []);
  await f.call(f.alice, 'complete', { message: handoff.id, outcome: 'rejected',
    reply: [{ intent: 'answer', text: 'My access expired. Keep the review.' }] });
  const [response] = await f.inbox(f.bob);
  assert.equal(response.replyTo, handoff.id);
  assert.equal(response.outcome, 'rejected');
});

test('selective triage preserves the exact alert set across a sparse backlog', async t => {
  const f = await trio(t);
  const count = 512;
  const expected = [];
  for (let n = 1; n <= count; n++) {
    const intent = n % 128 === 0 ? 'alert' : 'progress';
    const sent = await f.call(f.alice, 'send_message', { to: f.bob, parts: [{ intent, text: examples[intent] }] });
    if (intent === 'alert') expected.push(sent.id);
  }
  const scan = async (input: JsonRecord) => {
    const items: JsonRecord[] = [];
    let bytes = 0, pages = 0;
    for (;;) {
      const page = await f.call(f.bob, 'inbox', input);
      items.push(...page.items);
      pages++;
      bytes += Buffer.byteLength(JSON.stringify(page));
      if (!page.next) return { items, pages, bytes };
      assert.ok(page.next.input.after > (input.after ?? 0));
      input = page.next.input;
    }
  };
  const selected = await scan({ intent: 'alert' });
  const full = await scan({});
  assert.equal(full.items.length, count);
  assert.deepEqual(selected.items.map(item => item.id), expected);
  assert.deepEqual(selected.items, full.items.filter(item => item.parts.some((part: JsonRecord) => part.intent === 'alert')));
  assert.ok(selected.pages < full.pages && selected.bytes < full.bytes);
  t.diagnostic(JSON.stringify({ count, matches: expected.length, fullPages: full.pages, selectedPages: selected.pages,
    fullBytes: full.bytes, selectedBytes: selected.bytes }));
});

test('MCP carries the filter through oversized pages and correlates a typed reply', async t => {
  const workspace = tempWorkspace(t, 'flow-', { real: true });
  const owner = await connect(t, workspace, 'owner');
  const peer = await connect(t, workspace, 'peer');
  const ids: number[] = [];
  for (const intent of ['question', 'notice', 'question']) {
    const sent = await owner.call('messages', 'send', { to: 'peer', parts: [{ intent, text: 'Which revision?'.repeat(1500) }],
      contextId: 'build', replyRequired: intent === 'question', reasoning: 'Test paging' });
    if (intent === 'question') ids.push(sent.id);
  }
  const first = await peer.call('messages', 'read', { intent: 'question' });
  assert.equal(first.next.input.input.intent, 'question');
  const second = await peer.call(first.next.command, first.next.input.type, first.next.input.input);
  assert.equal(second.next, undefined);
  assert.deepEqual([...first.items, ...second.items].map(row => row.id), ids);
  const reply = [{ intent: 'answer', text: 'Revision 129' }];
  await peer.call('messages', 'complete', { message: ids[0], outcome: 'completed', reply });
  const answer = await owner.call('messages', 'read', { intent: 'answer' });
  assert.equal(answer.items[0].replyTo, ids[0]);
  assert.equal(answer.items[0].contextId, 'build');
  assert.deepEqual(answer.items[0].parts, reply);
  assert.equal((await peer.call('messages', 'read', { intent: 'notice' })).items.length, 1);
  await peer.close();
  await owner.close();
});
