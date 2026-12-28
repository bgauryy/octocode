import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

const script = new URL('../activation-tally.mjs', import.meta.url).pathname;
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });
const jsonl = (rows) => `${rows.map((row) => (typeof row === 'string' ? row : JSON.stringify(row))).join('\n')}\n`;

const init = { type: 'system', subtype: 'init', claude_code_version: '9.9.9', model: 'm1' };
const skill = (name, parent = null) => ({ type: 'assistant', parent_tool_use_id: parent, message: { content: [{ type: 'text', text: 'x' }, { type: 'tool_use', name: 'Skill', input: { skill: name } }] } });
const otherTool = { type: 'assistant', message: { content: [{ type: 'tool_use', name: 'Bash', input: { command: 'ls' } }] } };
const done = (cost) => ({ type: 'result', subtype: 'success', is_error: false, total_cost_usd: cost });

const REQUESTS = [
  { id: 'r1', set: 'tuning', expected: 'debugging' },
  { id: 'r2', set: 'tuning', expected: 'debugging' },
  { id: 'r3', set: 'tuning', expected: 'research' },
  { id: 'r4', set: 'heldout', expected: null },
  { id: 'r5', set: 'heldout', expected: null },
  { id: 'r6', set: 'heldout', expected: 'research' },
];

function fixture(dir, arms) {
  writeFileSync(join(dir, 'requests.jsonl'), jsonl(REQUESTS));
  for (const [arm, runs] of Object.entries(arms)) {
    mkdirSync(join(dir, 'runs', arm), { recursive: true });
    for (const [name, events] of Object.entries(runs)) writeFileSync(join(dir, 'runs', arm, `${name}.jsonl`), jsonl(events));
  }
}

test('tally classifies the first top-level Skill call and counts outcomes per set and arm', () => {
  const dir = mkdtempSync(join(tmpdir(), 'activation-tally-'));
  try {
    const runs = {
      r1: [init, skill('plugin:debugging'), done(0.1)],
      r2: [init, skill('nested', 'toolu_1'), skill('research'), done(0.2)],
      r3: [init, otherTool, done(0.3)],
      r4: [init, done(0.1)],
      r5: [init, skill('debugging'), done(0.1)],
      r6: [init, otherTool, 'truncated {'],
      'r6.2': [init, skill('research'), done(0.1)],
    };
    fixture(dir, { baseline: runs, candidate: runs });
    const result = run(join(dir, 'runs'), '--expected', join(dir, 'requests.jsonl'));
    assert.equal(result.status, 1, result.stdout);
    const body = JSON.parse(result.stdout);
    const outcomes = Object.fromEntries(body.runs.filter((r) => r.arm === 'baseline').map((r) => [`${r.id}${r.repeat ? `.${r.repeat}` : ''}`, r.outcome]));
    assert.deepEqual(outcomes, { r1: 'correct', r2: 'wrongRoute', r3: 'miss', r4: 'correctRejection', r5: 'falseTrigger', r6: 'runError', 'r6.2': 'correct' });
    const r6 = body.runs.find((r) => r.id === 'r6' && r.repeat === null);
    assert.equal(r6.badLines, 1);
    assert.deepEqual(body.arms, ['baseline', 'candidate']);
    for (const set of body.sets) {
      const counted = ['correct', 'miss', 'wrongRoute', 'correctRejection', 'falseTrigger', 'runError'].reduce((sum, key) => sum + set[key], 0);
      assert.equal(counted, set.runs);
    }
    const tuning = body.sets.find((s) => s.set === 'tuning' && s.arm === 'baseline');
    assert.deepEqual(tuning.winners, { research: 1 });
    assert.equal(tuning.costRuns, 3);
    assert.equal(body.runs[0].hostVersion, '9.9.9');
    assert.deepEqual(body.missing, []);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('tally exits 0 on full coverage, 1 on a missing run and 2 on bad input', () => {
  const dir = mkdtempSync(join(tmpdir(), 'activation-tally-'));
  try {
    const clean = Object.fromEntries(REQUESTS.map((r) => [r.id, [init, ...(r.expected ? [skill(r.expected)] : []), done(0.1)]]));
    fixture(dir, { a: clean });
    const expected = join(dir, 'requests.jsonl');
    const full = run(join(dir, 'runs'), '--expected', expected);
    assert.equal(full.status, 0, full.stdout);
    assert.ok(JSON.parse(full.stdout).sets.every((s) => s.correct + s.correctRejection === s.runs));

    const { r3: _dropped, ...partial } = clean;
    fixture(dir, { b: partial });
    const gap = run(join(dir, 'runs'), '--expected', expected);
    assert.equal(gap.status, 1);
    assert.deepEqual(JSON.parse(gap.stdout).missing, [{ arm: 'b', id: 'r3' }]);

    writeFileSync(join(dir, 'runs', 'a', 'unknown.jsonl'), jsonl([init, done(0)]));
    const unknown = run(join(dir, 'runs'), '--expected', expected);
    assert.equal(unknown.status, 2);
    assert.equal(JSON.parse(unknown.stdout).ok, false);
    writeFileSync(join(dir, 'bad.jsonl'), jsonl([{ id: 'x', set: 's' }]));
    assert.equal(run(join(dir, 'runs', 'b'), '--expected', join(dir, 'bad.jsonl')).status, 2);
    assert.equal(run('--expected', expected).status, 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('optional word ceilings count the final answer separately from routing', t => {
  const dir = mkdtempSync(join(tmpdir(), 'activation-length-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  fixture(dir, { arm: {
    'r1.1': [init, skill('debugging'), { ...done(0), result: 'one   two\nthree' }],
    'r1.2': [init, { ...done(0), result: 'one two three four' }],
    'r1.3': [init, skill('debugging'), done(0)],
    'r1.4': [init, skill('debugging'), { ...done(0), is_error: true, result: 'failed' }],
    'r1.5': [init, { ...done(0), result: '  ' }],
    r2: [init, done(0)],
  } });
  const expected = join(dir, 'requests.jsonl');
  const check = maxWords => {
    writeFileSync(expected, jsonl([{ ...REQUESTS[0], maxWords }, REQUESTS[1]]));
    return run(join(dir, 'runs'), '--expected', expected);
  };
  const result = check(3);
  assert.equal(result.status, 0, result.stdout);
  const { runs } = JSON.parse(result.stdout);
  const byRepeat = number => runs.find(row => row.repeat === number);
  assert.deepEqual(byRepeat(1).lengthCheck, { words: 3, maxWords: 3, passed: true });
  assert.equal(byRepeat(2).outcome, 'miss');
  assert.deepEqual(byRepeat(2).lengthCheck, { words: 4, maxWords: 3, passed: false });
  for (const n of [3, 4, 5]) assert.equal(byRepeat(n).lengthCheck.passed, null);
  assert.equal(runs.find(row => row.id === 'r2').lengthCheck, undefined);
  for (const bad of [0, -1, 1.5, '3', null]) assert.equal(check(bad).status, 2);
});

test('context checks require successful exact reads and flag extra tools independently of routing', async () => {
  const { parseRequests, tally } = await import('../activation-tally.mjs');
  const start = { ...init, cwd: '/project' };
  const read = (file_path, id = 't') => ({ type: 'assistant', message: { content: [
    { type: 'tool_use', name: 'Read', id, input: { file_path } },
  ] } });
  const result = (tool_use_id, is_error = false) => ({ type: 'user', message: { content: [
    { type: 'tool_result', tool_use_id, is_error, content: 'private' },
  ] } });
  const requests = contextFiles => parseRequests(jsonl([{ ...REQUESTS[0], contextFiles }]));
  const check = (events, files = ['current/a.md']) => tally(requests(files), [
    { file: 'arm/r1.jsonl', text: jsonl(events) },
  ]).runs[0].contextCheck;
  const ok = [start, skill('debugging'), read('/project/current/a.md'), result('t'), done(0)];
  assert.deepEqual(check(ok), { missing: [], extraCalls: 0, passed: true });
  assert.deepEqual(check([start, read('archive/a.md'), result('t'), done(0)]),
    { missing: ['current/a.md'], extraCalls: 1, passed: false });
  assert.equal(check([start, read('current/a.md'), result('t', true), done(0)]).passed, false);
  assert.equal(check([start, read('current/a.md'), result('other'), done(0)]).passed, null);
  assert.equal(check([start, read('current/a.md'), result('t'), read('current/a.md', 'u'), result('u'), done(0)]).extraCalls, 1);
  assert.equal(check([start, otherTool, done(0)], []).passed, false);
  assert.equal(check([start, skill('debugging'), done(0)], []).passed, true);
  assert.equal(check([start, { ...otherTool, parent_tool_use_id: 'nested' }, done(0)], []).passed, true);
  assert.equal(check([start, 'truncated {', done(0)], []).passed, null);
  assert.equal(check([start], []).passed, null);
  assert.equal(check([done(0)], []).passed, null);
  assert.equal(check([start, read('current/a.md'), read('other.md'), result('t'), done(0)]).passed, null);
  assert.equal(check([start, read('current/a.md'), result('t', 'false'), done(0)]).passed, null);
  const both = [start, read('current/a.md'), read('b.md', 'second'), result('second'), result('t'), done(0)];
  assert.equal(check(both, ['current/a.md', 'b.md']).passed, true);
  assert.equal(check([init, read('/project/current/a.md'), result('t'), done(0)]).passed, null);
  for (const bad of ['x', null, [''], ['../a'], ['/a'], ['a', 'a'], [1]]) assert.throws(() => requests(bad), /contextFiles/);
});

test('strict scoring requires correct activation and every requested check, preserving default diagnostics', t => {
  const dir = mkdtempSync(join(tmpdir(), 'activation-strict-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const expected = join(dir, 'requests.jsonl');
  const check = (calls, answer, constraints = {}) => {
    fixture(dir, { a: { r1: [{ ...init, cwd: dir }, ...calls, { ...done(0), result: answer }] } });
    writeFileSync(expected, jsonl([{ ...REQUESTS[0], maxWords: 2, ...constraints }]));
    const args = [join(dir, 'runs'), '--expected', expected];
    assert.equal(run(...args).status, 0);
    const result = run(...args, '--strict');
    const body = JSON.parse(result.stdout);
    assert.equal(result.status, body.ok ? 0 : 1);
    return body.ok;
  };
  const hit = [skill('debugging')];
  assert.equal(check(hit, 'two words'), true);
  assert.equal(check(hit, 'two words', { requiredText: ['missing'] }), false);
  assert.equal(check(hit, ' 21\n', { exactText: '21' }), true);
  assert.equal(check(hit, 'Answer 21', { exactText: '21' }), false);
  assert.equal(check(hit, 'two words', { expectedSkills: ['debugging'] }), false);
  assert.equal(check([], 'quiet', { expected: null, expectedSkills: [], requiredText: ['quiet'] }), true);
  assert.equal(check(hit, 'one too many'), false);
  assert.equal(check(hit, ''), false);
  assert.equal(check([], 'skipped'), false);
  assert.equal(check([skill('research')], 'wrong'), false);
  assert.equal(check([], 'quiet', { expected: null }), true);
  assert.equal(check(hit, 'unexpected', { expected: null }), false);
  assert.equal(check([...hit, otherTool], 'extra call', { contextFiles: [] }), false);
  assert.equal(check([...hit, 'truncated {'], 'uncertain'), false);
});

test('strict scoring rejects a correct first call without successful completion, even without a cap', t => {
  const dir = mkdtempSync(join(tmpdir(), 'activation-incomplete-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const expected = join(dir, 'requests.jsonl');
  for (const end of [[], [{ ...done(0), is_error: true }]]) {
    fixture(dir, { a: { r1: [init, skill('debugging'), ...end] } });
    writeFileSync(expected, jsonl([REQUESTS[0]]));
    const result = run(join(dir, 'runs'), '--expected', expected, '--strict');
    assert.equal(result.status, 1);
    assert.equal(JSON.parse(result.stdout).runs[0].complete, false);
  }
});

test('ordered skill checks require successful top-level results and preserve first-call scoring', async () => {
  const { parseRequests, tally } = await import('../activation-tally.mjs');
  const request = { ...REQUESTS[0], expectedSkills: ['debugging', 'research'], requiredText: ['--check', 'a.md'] };
  const requests = parseRequests(jsonl([request]));
  const call = (name, id) => {
    const event = skill(name);
    event.message.content[1].id = id;
    return event;
  };
  const result = (id, failed = false) => ({ type: 'user', message: { content: [
    { type: 'tool_result', tool_use_id: id, is_error: failed, content: 'private result' },
  ] } });
  const check = (events, answer = 'Use `--check` on a.md') => tally(requests, [{
    file: 'runs/r1.jsonl', text: jsonl([init, ...events, { ...done(0), result: answer }]),
  }]).runs[0];
  const a = call('plugin:debugging', 'a'), b = call('research', 'b');
  const complete = [a, b, result('b'), result('a')];
  const good = check([skill('ignored', 'parent'), ...complete]);
  assert.equal(good.sequenceCheck.passed, true);
  assert.equal(good.textCheck.passed, true);
  assert.doesNotMatch(JSON.stringify(good), /private result|Use /);
  assert.equal(check([a, result('a')]).outcome, 'correct');
  for (const events of [[a, result('a')], [b, a, result('a'), result('b')], [...complete, call('extra', 'c'), result('c')], [a, b, result('a'), result('b', true)]]) {
    assert.equal(check(events).sequenceCheck.passed, false);
  }
  for (const events of [[a, b, result('a')], [...complete, result('b')], [a, call('research', 'a'), result('a')], [a, b, result('b'), result('a', 'false')], [...complete, 'bad json']]) {
    assert.equal(check(events).sequenceCheck.passed, null);
  }
  assert.equal(check(complete, 'a.md --check-only').textCheck.passed, false);
  assert.equal(check(complete, 'a.md --check').textCheck.passed, true);
  assert.equal(check(complete, '').textCheck.passed, null);
  for (const expectedSkills of [null, [], [3], ['wrong'], ['debugging', 'debugging']]) {
    assert.throws(() => parseRequests(jsonl([{ ...request, expectedSkills }])), /expectedSkills/);
  }
  assert.throws(() => parseRequests(jsonl([{ ...request, exactText: '21' }])), /exactText/);
  assert.throws(() => parseRequests(jsonl([{ ...REQUESTS[0], exactText: ' ' }])), /exactText/);
  for (const requiredText of [null, [], [false], [' '], ['x', 'x']]) {
    assert.throws(() => parseRequests(jsonl([{ ...request, requiredText }])), /requiredText/);
  }
});
