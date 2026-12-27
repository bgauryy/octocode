// Offline. Rebuild the expected tasks from saved IDs and chart values.
import assert from 'node:assert/strict';
import { lines, read, usd, YES } from './study.mjs';
import { tasks, reader, visualTasks, alternative } from './agent.mjs';

const followup = process.argv.includes('--followup');
const source =
  process.argv.slice(2).find(arg => arg !== '--followup') ??
  new URL(followup ? 'followup.jsonl' : 'pairs.jsonl', import.meta.url);
const pairs = lines(source);
const pool = domain =>
  read(`${domain}-test.json`).rows.map(([ref, label]) => ({ ref, label }));
const expected = followup
  ? [...visualTasks(null, true)]
  : [...tasks(null, pool)];
assert.equal(pairs.length, expected.length);
const arms = ['without', 'with'];
const probability = x => Number.isFinite(x) && x >= 0 && x <= 1;
const sum = values => values.reduce((a, b) => a + b, 0);
const hit = (pair, arm, first = false) =>
  pair[arm].actions.at(first ? 0 : -1).read === pair.gold;
for (const [i, pair] of pairs.entries()) {
  const task = expected[i];
  assert.equal(pair.reader, reader);
  assert.equal(pair.domain, task.domain);
  assert.equal(pair.index, task.index);
  const keys = Object.keys(task.records);
  assert.deepEqual(
    keys.filter(k => task.matches(task.records[k])),
    [pair.gold]
  );
  assert.equal(
    Object.keys(pair).filter(k => arms.includes(k))[0],
    arms[pair.index % 2]
  );
  for (const arm of arms) {
    const { actions, ms, scout } = pair[arm];
    assert(ms > 0 && actions.length >= 1 && actions.length <= 2);
    assert.equal(actions.length, hit(pair, arm, true) ? 1 : 2);
    assert.equal(new Set(actions.map(a => a.read)).size, actions.length);
    for (const [turn, a] of actions.entries()) {
      assert(keys.includes(a.read));
      const lead =
        followup &&
        scout &&
        turn === 1 &&
        alternative(scout.advice, actions[0].read);
      assert.equal(Boolean(a.automatic), Boolean(lead));
      if (lead) {
        assert.equal(a.read, lead);
        assert.equal(a.input + a.output + a.cached, 0);
        continue;
      }
      assert(
        a.input > 0 && a.output > 0 && a.cached >= 0 && a.cached <= a.input
      );
    }
    if (arm === 'without') {
      assert(!scout);
      continue;
    }
    const { run, advice } = scout;
    assert(
      run.calls === 1 &&
        run.inputTokens > 0 &&
        run.outputTokens > 0 &&
        run.previewMs > 0 &&
        run.liveMs > 0 &&
        run.previewMs + run.liveMs <= ms
    );
    if (task.image) {
      assert(probability(advice.fit));
      assert(
        advice.fit >= YES
          ? keys.includes(advice.choice)
          : advice.choice === null
      );
    } else {
      assert.deepEqual(Object.keys(advice.relevance), keys);
      assert(Object.values(advice.relevance).every(probability));
    }
  }
}

// Exploratory replay only. Preserve the observed first action. On a verified
// miss, spend the second read on a strong untested lead when one exists.
function replay({ actions, scout }) {
  const [first, second] = actions;
  if (!second) return first.read;
  return alternative(scout.advice, first.read) ?? second.read;
}

function summarize(rows, arm) {
  const actions = rows.flatMap(p => p[arm].actions);
  const runs = rows.flatMap(p => p[arm].scout?.run ?? []);
  const total = (list, key) => sum(list.map(a => a[key]));
  const providerInput = total(runs, 'inputTokens');
  const other = arm === 'with' ? 'without' : 'with';
  const wins = first =>
    rows.filter(p => hit(p, arm, first) && !hit(p, other, first)).length;
  return {
    first: rows.filter(p => hit(p, arm, true)).length,
    verified: rows.filter(p => hit(p, arm)).length,
    firstWins: wins(true),
    verifiedWins: wins(false),
    reads: actions.length,
    automatic: actions.filter(a => a.automatic).length,
    prompt: total(actions, 'input'),
    cached: total(actions, 'cached'),
    output: total(actions, 'output'),
    calls: total(runs, 'calls'),
    providerInput,
    providerOutput: total(runs, 'outputTokens'),
    usd: usd(providerInput),
    previewMs: Math.round(total(runs, 'previewMs')),
    liveMs: Math.round(total(runs, 'liveMs')),
    wallMs: Math.round(
      total(
        rows.map(p => p[arm]),
        'ms'
      )
    ),
  };
}

for (const domain of [...new Set(pairs.map(p => p.domain)), 'all']) {
  const rows = pairs.filter(p => domain === 'all' || p.domain === domain);
  process.stdout.write(
    `${JSON.stringify({
      domain,
      n: rows.length,
      replayVerified: rows.filter(p => replay(p.with) === p.gold).length,
      changedReads: rows.filter(
        p => replay(p.with) !== p.with.actions.at(-1).read
      ).length,
      ...Object.fromEntries(arms.map(arm => [arm, summarize(rows, arm)])),
    })}\n`
  );
}
