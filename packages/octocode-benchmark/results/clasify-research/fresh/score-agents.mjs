// Offline. Check the saved decisions against regenerated task keys, not self-reported wins.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { readFileSync } from 'node:fs';
import { reader } from '../agent.mjs';
import { read, lines, usd, YES } from '../study.mjs';
import { fresh, sha } from './pools.mjs';
import { keys, imageTasks, textTasks } from './tasks.mjs';

const [phase, dir] = process.argv.slice(2);
assert(['primary', 'followup'].includes(phase));
const version = sha(read(`fresh/${phase}-guide.json`).join('\n'));
const domains = [...Object.keys(fresh), 'icon', 'figure'];
const expected = domains.flatMap(domain => {
  const all = Object.hasOwn(fresh, domain)
    ? textTasks(
        domain,
        [1, 2].flatMap(i =>
          read(`fresh/result-${domain}-${i}.json`).rows.map(
            ([ref, label, digest]) => ({ ref, label, digest })
          )
        )
      )
    : imageTasks(domain, read('fresh/visuals.json'));
  return phase === 'primary' ? all.slice(0, -4) : all.slice(-4);
});
const pairs = dir
  ? expected.map(t =>
      JSON.parse(
        readFileSync(join(dir, `${phase}-${t.domain}-${t.index}.json`))
      )
    )
  : lines(new URL(`${phase}.jsonl`, import.meta.url));
assert.equal(pairs.length, expected.length);
const hit = (p, a, n = -1) => p.gold.includes(p[a].actions.at(n).read);
const isProbability = x => Number.isFinite(x) && x >= 0 && x <= 1;
function validateAction(action, options) {
  assert(options.includes(action.read));
  for (const n of [action.input, action.output, action.cached])
    assert(Number.isSafeInteger(n) && n >= 0);
  assert(action.input > 0 && action.output > 0);
}
for (const [i, p] of pairs.entries()) {
  const t = expected[i];
  assert.deepEqual(
    [p.domain, p.index, p.gold, p.reader, p.phase, p.version],
    [t.domain, t.index, t.gold, reader, phase, version]
  );
  const options = keys(t.choices);
  validateAction(p.route, ['direct', 'clasify']);
  assert(p.route.ms > 0);
  for (const a of ['direct', 'assisted']) {
    const { actions, ms } = p[a];
    assert(ms > 0);
    assert.equal(actions.length, hit(p, a, 0) ? 1 : 2);
    assert.equal(new Set(actions.map(r => r.read)).size, actions.length);
    for (const action of actions) validateAction(action, options);
  }
  assert(!p.direct.usage && !p.direct.advice);
  if (p.assisted.failure) {
    assert.equal(p.assisted.failure, 'invalidClassificationRequest');
    assert(!p.assisted.usage && !p.assisted.advice);
    continue;
  }
  const {
    usage,
    advice: { probabilities, lead, fit },
  } = p.assisted;
  assert.equal(usage.calls, 1);
  assert(
    usage.inputTokens > 0 &&
      usage.outputTokens > 0 &&
      usage.liveMs > 0 &&
      usage.previewMs > 0
  );
  assert(p.assisted.ms >= usage.previewMs + usage.liveMs);
  assert.deepEqual(Object.keys(probabilities).sort(), options);
  assert(Object.values(probabilities).every(isProbability));
  const best = Math.max(...Object.values(probabilities));
  if (t.target) assert(isProbability(fit));
  if ((fit ?? best) < YES) assert.equal(lead, null);
  else assert.equal(probabilities[lead], best);
}
const round = n => Number(n.toFixed(3));
function metrics(rows, mode) {
  const sum = {
    first: 0,
    verified: 0,
    reads: 0,
    input: 0,
    cached: 0,
    output: 0,
    calls: 0,
    failed: 0,
    inputTokens: 0,
    outputTokens: 0,
    previewMs: 0,
    liveMs: 0,
    ms: 0,
  };
  for (const p of rows) {
    const optional = mode === 'optional';
    const useScout = optional
      ? p.route.read === 'clasify'
      : !Object.hasOwn(fresh, p.domain);
    const a =
      optional || mode === 'imageMatching'
        ? useScout
          ? 'assisted'
          : 'direct'
        : mode;
    const { actions, usage, ms } = p[a];
    if (p[a].failure) sum.failed++;
    sum.first += Number(hit(p, a, 0));
    sum.verified += Number(hit(p, a));
    sum.reads += actions.length;
    sum.ms += ms + (optional ? p.route.ms : 0);
    for (const action of optional ? [p.route, ...actions] : actions)
      for (const key of ['input', 'cached', 'output']) sum[key] += action[key];
    if (usage)
      for (const key of [
        'calls',
        'inputTokens',
        'outputTokens',
        'previewMs',
        'liveMs',
      ])
        sum[key] += usage[key];
  }
  for (const k of ['ms', 'liveMs', 'previewMs']) sum[k] = round(sum[k]);
  return { ...sum, usd: usd(sum.inputTokens) };
}
function report(set, rows) {
  const count = f => rows.filter(f).length;
  const changes = n => ({
    gained: count(p => !hit(p, 'direct', n) && hit(p, 'assisted', n)),
    lost: count(p => hit(p, 'direct', n) && !hit(p, 'assisted', n)),
  });
  const leads = rows.filter(p => p.assisted.advice?.lead);
  const results = {
    phase,
    set,
    n: rows.length,
    first: changes(0),
    verified: changes(-1),
    leads: leads.length,
    correct: leads.filter(p => p.gold.includes(p.assisted.advice.lead)).length,
    followed: leads.filter(
      p => p.assisted.actions[0].read === p.assisted.advice.lead
    ).length,
  };
  for (const mode of ['direct', 'assisted', 'optional', 'imageMatching'])
    results[mode] = metrics(rows, mode);
  process.stdout.write(`${JSON.stringify(results)}\n`);
}
for (const domain of domains)
  report(
    domain,
    pairs.filter(p => p.domain === domain)
  );
report(
  'text',
  pairs.filter(p => Object.hasOwn(fresh, p.domain))
);
report(
  'visual',
  pairs.filter(p => !Object.hasOwn(fresh, p.domain))
);
report('all', pairs);
if (pairs.some(p => p.assisted.failure))
  report(
    'both available',
    pairs.filter(p => !p.assisted.failure)
  );
