import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { planSources, rankSources } from '../scripts/rank-sources.mjs';

const cli = (args, data = '') => spawnSync(process.execPath, [
  fileURLToPath(new URL('../scripts/rank-sources.mjs', import.meta.url)), ...args,
], { input: data, encoding: 'utf8' });

test('the getting-started example runs offline and outputs only a preview', () => {
  const example = cli(['--example']);
  assert.equal(example.status, 0);
  const inventory = JSON.parse(example.stdout);
  const result = cli([], example.stdout);
  assert.equal(result.status, 0);
  assert.deepEqual(JSON.parse(result.stdout), planSources(inventory));
  const [query] = planSources(inventory).queries;
  assert.ok(query.preview && query.each);
  assert.ok(Object.keys(query.questions).length > 1);
  assert.equal(cli(['--checked', 'file'], example.stdout).status, 2);
});

const input = {
  sources: [
    { ref: 'paper', text: 'A' }, { ref: 'code', text: 'B' },
    { ref: 'mirror', text: 'A' }, { ref: 'test', text: 'C' },
  ],
  questions: { support: { instructions: 'Shows the effect.' }, rival: { instructions: 'Shows a counterexample.' } },
};
const [support, rival] = Object.keys(planSources(input).queries[0].questions);
const reply = () => ({ results: [{ index: 0, data: {
  coverage: { totalUnits: 3, answered: 3, quiet: 1 },
  units: {
    1: { [support]: { noul: 0.95 }, [rival]: { noul: 0.1 } },
    2: { [support]: { noul: 0.1 }, [rival]: { noul: 0.1 } },
    0: { [support]: { noul: 0.5 }, [rival]: { noul: 0.9 } },
  },
} }] });

test('research plan is a preview with independent units and no local references', () => {
  const { queries: [q] } = planSources(input);
  assert.equal(q.preview, true);
  assert.equal(q.each, true);
  assert.equal(q.view, 'details');
  assert.equal(q.maxRequests, 1);
  assert.deepEqual(q.content, ['A','B','C']);
  assert.equal(q.questions[rival].type, 'noul');
  assert.throws(() => planSources({ ...input, sources: [...input.sources, { ref: 'paper', text: 'D' }] }));
  assert.throws(() => planSources({ ...input, questions: {} }));
});

test('independent queues retain quiet items, stable ties and every original citation', () => {
  const { rankings, sources } = rankSources(input, reply());
  assert.deepEqual(rankings.support.map(r => r.unit), [1,0,2]);
  assert.deepEqual(rankings.rival.map(r => r.unit), [0,1,2]);
  assert.deepEqual(sources[0], ['paper','mirror']);
  assert.equal(rankings.support[2].noul, 0.1);
});

test('a reply belongs to one ordered inventory, question set and plan', () => {
  const r = reply();
  const changes = [
    { sources: input.sources.toReversed() },
    { sources: input.sources.map(s => ({ ...s, ref: `${s.ref}@new` })) },
    { sources: input.sources.map(s => ({ ...s, text: `${s.text}!` })) },
    { questions: { ...input.questions, support: { instructions: 'Different claim.' } } },
    { model: 'another-model' },
    { maxRequests: 2 },
  ];
  for (const change of changes)
    assert.throws(() => rankSources({ ...input, ...change }, r), /batch/i);
  assert.deepEqual(planSources(input), planSources(structuredClone(input)));
  const duplicate = { ...input, sources: [...input.sources, input.sources[0]] };
  assert.deepEqual(rankSources(duplicate, r), rankSources(input, r));
  r.results[0].data.units = {};
  assert.throws(() => rankSources(input, r), /batch/i);
});

test('checking a source once surfaces all its strong questions, including secondary matches', () => {
  const r = reply();
  r.results[0].data.units[0][support].noul = 0.8;
  assert.deepEqual(rankSources(input, r).nextReads, [
    { unit: 1, questions: ['support'] }, { unit: 0, questions: ['support','rival'] },
  ]);
});

test('a later page cannot be mistaken for a complete reply', () => {
  const r = reply();
  r.results[0].data.responsePagination = { next: { input: {} } };
  assert.throws(() => rankSources(input, r), /remaining pages/);
});

test('mixed keys and untagged replies never supply a partial recommendation', () => {
  const other = planSources({ ...input, model: 'different' });
  const [foreign] = Object.keys(other.queries[0].questions);
  for (const key of [foreign, 'support']) {
    const r = reply();
    r.results[0].data.units[2] = { [key]: { noul: 1 } };
    assert.throws(() => rankSources(input, r), /batch/i);
  }
});

test('one failed judgment leaves the other question usable for the same source', () => {
  const r = reply();
  const data = r.results[0].data;
  data.units[0][support] = { status: 'error', error: { error: 'Unavailable' } };
  data.coverage.answered--;
  data.coverage.error = 1;
  const out = rankSources(input, r);
  assert.deepEqual(out.unscored.support, [0]);
  assert.equal(out.rankings.rival[0].unit, 0);
  data.units[0].unrelated = { noul: 1 };
  assert.throws(() => rankSources(input, r));
});

test('missing observations stay separate from zero and malformed replies cannot decide', () => {
  const r = reply();
  const data = r.results[0].data;
  delete data.units[0];
  data.coverage.answered--;
  data.coverage.unassessed = 1;
  data.units[2][support].noul = 0;
  const out = rankSources(input, r);
  assert.deepEqual(out.unscored.support, [0]);
  assert.deepEqual(out.rankings.support.at(-1), { unit: 2, noul: 0 });
  data.units[1][support].noul = 2;
  assert.throws(() => rankSources(input, r));
  assert.throws(() => rankSources(input, { results: [] }));
  assert.throws(() => rankSources(input, { results: [{ data: { preview: {} } }] }));
  assert.throws(() => rankSources(input, { ...reply(), next: { input: {} } }));
  const mismatch = reply();
  mismatch.results[0].data.coverage.totalUnits++;
  assert.throws(() => rankSources(input, mismatch));
});

const exclusive = {
  sources: input.sources,
  questions: {
    topic: { type: 'choice', instructions: 'Pick the main topic.', criteria: { a: 'Topic A', b: 'Topic B' } },
    fits: { instructions: 'Does topic A or B apply?' },
  },
};

test('criteria alone can define a noul and malformed criteria stay local', () => {
  const criteria = { true: 'Confirms.', false: 'Refutes.' };
  const ask = q => Object.values(planSources({ ...input, questions: { test: q } }).queries[0].questions)[0];
  assert.deepEqual(ask({ criteria }), { type: 'noul', criteria });
  assert.deepEqual(ask({ criteria: { false: 'Logs only.' } }).criteria, { false: 'Logs only.' });
  assert.throws(() => ask({ criteria: { yes: 'Only one side.' } }));
  assert.throws(() => ask({ criteria: { true: [] } }));
});

test('one next read per question, shared leads once, no low or missing lead promoted', () => {
  const r = reply();
  const data = r.results[0].data;
  assert.deepEqual(rankSources(input, r).nextReads, [
    { unit: 1, questions: ['support'] }, { unit: 0, questions: ['rival'] },
  ]);
  data.units[0][support].noul = 0.98;
  assert.deepEqual(rankSources(input, r).nextReads, [{ unit: 0, questions: ['support', 'rival'] }]);
  data.units[0][support].noul = 0.7;
  data.units[0][rival] = { status: 'unassessed' };
  assert.deepEqual(rankSources(input, r, ['code']).nextReads, [{ unit: 0, questions: ['support'] }]);
  assert.deepEqual(rankSources(input, r, ['code','mirror']).nextReads, []);
  assert.throws(() => rankSources(input, r, ['unknown']));
  assert.throws(() => rankSources(input, r, 'code'));
});

test('resuming only affects advice, keeps evidence and reports unresolved scope', () => {
  const r = reply();
  r.results[0].data.warnings = ['Check the original window.'];
  const before = rankSources(input, r);
  const resumed = rankSources(input, r, ['paper', 'paper']);
  assert.deepEqual(resumed.nextReads, [{ unit: 1, questions: ['support'] }]);
  assert.deepEqual(resumed.sources, before.sources);
  assert.deepEqual(resumed.rankings, before.rankings);
  assert.deepEqual(resumed.warnings, r.results[0].data.warnings);
  assert.throws(() => rankSources(input, { ...r, results: [{ ...r.results[0], responsePagination: { next: {} } }] }));
});
test('exclusive routing requires one companion and never borrows another unit’s yes', () => {
  const [q] = planSources(exclusive).queries;
  const [topic, fits] = Object.keys(q.questions);
  assert.equal(q.questions[topic].type, 'choice');
  assert.equal(q.questions[fits].type, 'noul');
  assert.throws(() => planSources({ ...exclusive, questions: { topic: exclusive.questions.topic } }));
  assert.throws(() => planSources({ ...exclusive, questions: { ...exclusive.questions, extra: input.questions.rival } }));
  const r = reply();
  r.results[0].data.units = {
    0: { [topic]: { choice: 'b' }, [fits]: { noul: 0.7 } },
    1: { [topic]: { choice: 'a' }, [fits]: { noul: 0.69 } },
    2: { [topic]: { choice: 'a' }, [fits]: { status: 'error' } },
  };
  const out = rankSources(exclusive, r);
  assert.deepEqual(out.routes, [{ unit: 0, choice: 'b', fit: 0.7 }]);
  assert.deepEqual(out.review, [1,2]);
  const changed = structuredClone(exclusive);
  changed.questions.topic.criteria.b = 'Different destination';
  assert.throws(() => rankSources(changed, r), /batch/i);
  assert.equal(out.rankings, undefined);
  r.results[0].data.units[0][topic].choice = 'missing';
  assert.throws(() => rankSources(exclusive, r));
});
