// Render only the new paid study. Keep private answers, tool calls and reviewer notes out of the export.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { median, rows } from './release-report.mjs';
import { asCsv, report } from './panel-report.mjs';
import { requestUsage } from './request-usage.mjs';
import { sessionDir } from './blind-panel.mjs';

const root = resolve(import.meta.dirname, '../../..');
const doc = join(root, 'docs/GH_CLI_VS_OCTOCODE_V20.md');
const dir = resolve(import.meta.dirname, '../results/tool-efficiency/paid');
const read = p => readFileSync(p, 'utf8');
const hash = s => createHash('sha256').update(s).digest('hex');
const sum = (xs, key) => xs.reduce((n, x) => n + Number(x[key]), 0);
const fmt = n =>
  Number(n).toLocaleString('en-US', { maximumFractionDigits: 1 });
const time = s => {
  const tenths = Math.round(s * 10);
  return `${Math.floor(tenths / 600)}m ${((tenths % 600) / 10).toFixed(1).padStart(4, '0')}s`;
};
const arms = ['v19', 'v20', 'gh'];
const keys = [
  '3way-summary',
  '3way-questions',
  'reviews',
  'v19-reviews',
  'panel-costs',
  'request-usage',
];
const file = k => `octo-carbon-${k}.csv`;
const link = k =>
  `../packages/octocode-benchmark/results/tool-efficiency/paid/${k}`;

// Recompute the arithmetic from the exported counters. This check also runs
// on a public checkout without access to the private event stream.
function usageTable(records, sessions, turns) {
  assert.equal(records.length, sum(sessions, 'modelRequests'));
  const count = text => {
    assert.match(text, /^(0|[1-9]\d*)$/, 'Missing or invalid request count');
    assert(Number.isSafeInteger(+text));
    return +text;
  };
  return sessions
    .map(session => {
      const { arm } = session;
      const requests = records.filter(r => r.arm === arm);
      assert.equal(requests.length, +session.modelRequests);
      let previous = 0,
        offset = 0;
      for (const turn of turns) {
        const start = offset;
        while (requests[offset]?.question === turn.question) {
          const row = requests[offset++];
          const index = offset - start;
          assert.equal(count(row.index), index);
          const input = count(row.input),
            cached = count(row.cached);
          count(row.output);
          if (index === 1) count(row.turnCompactions);
          else assert.equal(row.turnCompactions, '');
          const uncached = input - cached;
          const growth = Math.max(0, input - previous);
          assert.equal(count(row.previousInput), previous);
          assert.equal(count(row.inputIncrease), growth);
          assert.equal(count(row.uncached), uncached);
          assert.equal(
            count(row.uncachedWithinIncrease),
            Math.min(growth, uncached)
          );
          assert.equal(
            count(row.uncachedBeyondIncrease),
            Math.max(0, uncached - growth)
          );
          previous = input;
        }
        assert(offset > start, 'Missing or out-of-order requests');
        const group = requests.slice(start, offset);
        assert.equal(sum(group, 'input'), +turn[`${arm}TotalInput`]);
        assert.equal(sum(group, 'uncached'), +turn[`${arm}Uncached`]);
      }
      assert.equal(offset, requests.length);
      assert.equal(sum(requests, 'cached'), +session.cachedInput);
      assert.equal(sum(requests, 'output'), +session.outputTokens);
      assert.equal(sum(requests, 'turnCompactions'), +session.compactions);
      assert.equal(
        sum(
          requests.filter(r => r.index === '1'),
          'uncached'
        ),
        +session.firstFresh
      );
      const within = sum(requests, 'uncachedWithinIncrease');
      const beyond = sum(requests, 'uncachedBeyondIncrease');
      assert.equal(within + beyond, +session.uncachedInput);
      return `| ${arm === 'gh' ? 'GitHub CLI' : arm} | ${fmt(within)} | ${fmt(beyond)} | ${fmt(session.uncachedInput)} |`;
    })
    .join('\n');
}

function pairedSavings(turns, base, v20) {
  const { arm } = base;
  const name = arm === 'gh' ? 'GitHub CLI' : arm;
  const field = arm + 'Uncached';
  const quality = arm === 'gh' ? 'v20QualityVsGh' : 'v20QualityVsV19';
  const cheaper = turns.filter(t => +t.v20Uncached < +t[field]);
  const comparable = cheaper.filter(t => +t[quality] >= +t[arm + 'Quality']);
  const delta = t => t[field] - t.v20Uncached;
  const largest = turns.reduce((a, b) => (delta(b) > delta(a) ? b : a));
  const rest = base.uncachedInput - largest[field];
  const saving =
    rest > 0
      ? (100 * (1 - (v20.uncachedInput - largest.v20Uncached) / rest)).toFixed(
          1
        ) + '%'
      : '—';
  return `| ${name} | ${fmt(base.uncachedInput - v20.uncachedInput)} | ${cheaper.length} | ${comparable.length} | ${largest.question} (${fmt(delta(largest))}) | ${saving} |`;
}

export function renderStudy(raw, meta, pin) {
  assert.equal(
    meta.nativeSha256,
    pin,
    'Study and packaged benchmark binaries differ'
  );
  assert.match(pin, /^[0-9a-f]{64}$/);
  assert.match(meta.questionsSha256, /^[0-9a-f]{64}$/);
  assert.match(meta.revision, /^[0-9a-f]{40}$/);
  const table = k => {
    assert.equal(typeof raw[k], 'string', `Missing study table ${k}`);
    assert.equal(hash(raw[k]), meta.sha256[k], `Changed study table ${k}`);
    return rows(raw[k]);
  };
  const totals = table('3way-summary'),
    turns = table('3way-questions'),
    costs = table('panel-costs');
  assert.equal(totals.length, 3);
  assert.equal(turns.length, 30);
  assert.deepEqual(
    turns.map(t => t.question),
    Array.from({ length: 30 }, (_, i) => `Q${i + 1}`)
  );
  const sessions = arms.map(a => totals.find(r => r.arm === a));
  const usage = usageTable(table('request-usage'), sessions, turns);
  for (const r of sessions) {
    assert.equal(+r.questions, turns.length);
    assert.equal(+r.failedTurns, 0);
    for (const [key, name] of [
      ['TotalInput', 'totalContextInput'],
      ['Uncached', 'uncachedInput'],
      ['Bytes', 'payloadBytes'],
    ]) {
      assert.equal(sum(turns, r.arm + key), +r[name]);
    }
    assert.equal(+r.totalContextInput - r.cachedInput, +r.uncachedInput);
    assert.equal(+r.firstFresh + Number(r.laterFresh), +r.uncachedInput);
    assert(
      Math.abs(sum(turns, `${r.arm}WallS`) - r.turnWallS) <=
        (turns.length + 1) * 0.005
    );
  }
  const accepted = costs.filter(r => r.accepted === 'true');
  assert.equal(accepted.length, 120);
  for (const r of costs) {
    if ([r.input, r.cached, r.uncached].every(Boolean))
      assert.equal(r.input - r.cached, +r.uncached);
  }
  const evidence = [];
  const panels = ['v19', 'gh'].map(arm => {
    const reviews = table(arm === 'gh' ? 'reviews' : 'v19-reviews');
    assert.equal(reviews.length, 60);
    const base = sessions.find(s => s.arm === arm);
    const v = sessions[1];
    const pref = `${arm}VsV20Pref`;
    for (const t of turns) {
      const pair = reviews.filter(r => r.question === t.question);
      assert.equal(pair.length, 2);
      assert.equal(new Set(pair.map(r => r.judge)).size, 2);
      assert.deepEqual(
        accepted
          .filter(r => r.baseline === arm && r.question === t.question)
          .map(r => r.judge)
          .sort(),
        ['Carbon', 'Neon']
      );
      const choice = new Set(pair.map(r => r.preference ?? r.winner));
      assert.equal(t[pref], choice.size === 1 ? [...choice][0] : 'split');
      for (const metric of ['Quality', 'Depth']) {
        assert.equal(sum(pair, arm + metric) / 2, +t[arm + metric]);
        assert.equal(
          sum(pair, `v20${metric}`) / 2,
          +t[`v20${metric}Vs${arm === 'gh' ? 'Gh' : 'V19'}`]
        );
      }
    }
    const votes = label => turns.filter(t => t[pref] === label).length;
    const scores = [base, v].map(s => {
      const validate = (metric, value) => {
        const key = arm + 'Panel' + metric;
        assert.equal(+s[key], +value.toFixed(4), key);
      };
      const mean = metric => {
        const avg = sum(reviews, s.arm + metric) / reviews.length;
        validate(metric, avg);
        return avg.toFixed(1);
      };
      const supported = new Map();
      for (const r of reviews) {
        const value = r[s.arm + 'Supported'];
        assert.match(value, /^(1|0|true|false)$/);
        if (value === '1' || value === 'true')
          supported.set(r.question, (supported.get(r.question) ?? 0) + 1);
      }
      const count = [...supported.values()].filter(n => n === 2).length;
      validate('UnanimousSupport', count);
      validate('UnanimousWins', votes(s.arm));
      return { quality: mean('Quality'), depth: mean('Depth'), count };
    });
    const [before, after] = scores;
    const label = arm === 'gh' ? 'GitHub CLI' : arm;
    evidence.push(
      `| ${label} | ${before.depth} | ${after.depth} | ${before.count}/${turns.length} | ${after.count}/${turns.length} |`
    );
    return `| ${label} | ${before.quality} | ${after.quality} | ${votes(arm)} | ${votes('v20')} | ${votes('tie')} | ${votes('split')} |`;
  });
  const metrics = [
    ['Total input including cache', 'totalContextInput'],
    ['Uncached input', 'uncachedInput'],
    ['Uncached on the first request of each turn', 'firstFresh'],
    ['Uncached on later requests', 'laterFresh'],
    ['Cached input', 'cachedInput'],
    ['Output tokens', 'outputTokens'],
    ['Model requests', 'modelRequests'],
    ['Tool calls', 'toolCalls'],
    ['Tool text delivered, bytes', 'deliveredBytes'],
    ['Calls with errors', 'genuineErrors'],
    ['Trimmed calls', 'contextTrimmedCalls'],
    ['Conversation compactions', 'compactions'],
    ['Session time', 'sessionWallS'],
    ['Median turn, s', 'medianWallS'],
    ['95th percentile turn, s', 'p95WallS'],
  ];
  const middle = arms.map(a => fmt(median(turns.map(t => +t[a + 'Uncached']))));
  const body = metrics
    .map(
      ([label, key]) =>
        `| ${label} | ${sessions.map(s => (!s[key] ? 'Unknown' : key === 'sessionWallS' ? time(+s[key]) : fmt(s[key]))).join(' | ')} |`
    )
    .join('\n');
  const questions = turns
    .map(t => {
      const inputs = arms.map(a => +t[`${a}Uncached`]);
      const min = Math.min(...inputs);
      return `| ${t.question} | ${inputs.map(i => (i === min ? `**${fmt(i)}**` : fmt(i))).join(' | ')} | ${fmt(t.v19Quality)} → ${fmt(t.v20QualityVsV19)} | ${fmt(t.ghQuality)} → ${fmt(t.v20QualityVsGh)} | ${t.v19VsV20Pref} | ${t.ghVsV20Pref} |`;
    })
    .join('\n');
  const rejected = costs.length - accepted.length;
  const known = costs.filter(r => r.uncached !== '' && r.output !== '');
  const usageNote =
    known.length < costs.length
      ? ' Some attempts lack counters, so total judge usage is unknown.'
      : '';
  const v = sessions[1];
  const ratio = s => {
    const pct = 100 * (v.uncachedInput / s.uncachedInput - 1);
    return `${Math.abs(pct).toFixed(1)}% ${pct < 0 ? 'less' : 'more'} than ${s.arm === 'gh' ? 'GitHub CLI' : s.arm}`;
  };
  const fastest = sessions.toSorted(
    (a, b) => a.sessionWallS - b.sessionWallS
  )[0];
  return `## Latest paid comparison

**90 answers and 120 reviews of anonymized answer pairs.** The Octocode agent ran Gemini 4 Carbon at low reasoning effort in three separate sessions, each with the same 30 questions. For uncached input, v20 used ${ratio(sessions[0])} and ${ratio(sessions[2])}. ${fastest.arm === 'gh' ? 'GitHub CLI' : fastest.arm} finished fastest at ${time(+fastest.sessionWallS)}. Each setup ran once. The sessions ran concurrently on a shared machine, alongside tool measurements and reviews. Network and model wait time count toward elapsed time.

| Session metric | Octocode 19.1.0 | Octocode 20.4.0 | GitHub CLI ${meta.ghVersion} |
|---|---:|---:|---:|
${body}
| Median uncached input per question | ${middle.join(' | ')} |

The two uncached subtotals split each turn at its first model request. The first request can include earlier conversation history. A call with an error can be followed by a successful retry. All 90 turns completed.

The v20 goals were at most 500,000 uncached input tokens, 28 minutes and 120 tool calls, with mean quality of at least 9.9 against GitHub CLI. v20 met ${[v.uncachedInput <= 500000, v.sessionWallS <= 1680, v.toolCalls <= 120, v.ghPanelQuality >= 9.9].filter(Boolean).length} of these four goals.

### Quality and token savings by question

Each comparison covers all ${turns.length} questions. "Both" counts questions where v20 used strictly fewer uncached input tokens and earned an equal or higher mean quality score from the two judges. Scores measure correctness and completeness. Judges also recorded a separate preference.

| Baseline | Uncached tokens saved | Fewer tokens | Both | Largest saving (tokens) | Saving without that question |
|---|---:|---:|---:|---:|---:|
${[sessions[0], sessions[2]].map(base => pairedSavings(turns, base, v)).join('\n')}

The final column removes the same question from both totals and recalculates the percentage. It shows how much the largest saving affected this run. Later turns still include earlier conversation history. The percentages describe token use, and provider charges are unavailable.

### Uncached input and conversation growth

The [request ledger](${link(file('request-usage'))}) compares each request with the previous request in the same session, including across questions. Growth starts from zero for the first request. A smaller input counts as zero growth.

| Session | Within growth | Beyond growth | Total uncached tokens |
|---|---:|---:|---:|
${usage}

For example, if input grows by 200 tokens and 500 tokens are uncached, 200 count within growth and 300 beyond it. This splits the same uncached total shown above. A conversation can change or be compacted without growing. The counts alone cannot explain why tokens were uncached.

### Reviews of the new sessions

Gemini 4 Carbon and Gemini 4 Neon independently compared the same v20 answers against each baseline in reversed order. Scores are means out of ten. Wins and ties require agreement. A split means the judges differed. Carbon also wrote the answers.

| Baseline | Baseline score | v20 score | Baseline wins | v20 wins | Ties | Splits |
|---|---:|---:|---:|---:|---:|---:|
${panels.join('\n')}

The [judging rubric](../packages/octocode-benchmark/instructions/judge.md) scores depth out of five for reasoning and evidence. "Supported" requires both judges to confirm that every required material claim was present and supported. Each panel reviewed the same v20 answers against a different baseline.

| Baseline | Baseline depth | v20 depth | Baseline supported | v20 supported |
|---|---:|---:|---:|---:|
${evidence.join('\n')}

The [review log](${link(file('panel-costs'))}) counts ${costs.length} attempts, including ${rejected} unaccepted attempt${rejected === 1 ? '' : 's'}. The ${known.length} attempts with recorded usage consumed ${fmt(sum(known, 'uncached'))} uncached input tokens and ${fmt(sum(known, 'output'))} output tokens.${usageNote} Judge usage is separate from the research totals.

### New results by question

All three sessions used the same ordered prompts from [the GitHub bank](https://github.com/bgauryy/octocode/tree/${meta.revision}/packages/octocode-benchmark/questions/github), with [Q13 restricted to patch metadata](${link('Q13.md')}). Compare the three arms within this run. The [issue](https://github.com/redis/redis/issues/15389) and [merged pull request](https://github.com/redis/redis/pull/15433) are the references for Q13. The [27 December study](../packages/octocode-benchmark/results/tool-efficiency/paid-906bf451b25a/study.json) used the same prompts on an earlier build. Live repositories and provider caches can change between runs. Each row shows uncached input with the lowest value in bold. Each arrow compares the baseline's mean quality score with v20's score on that panel. The last two columns give the judges' preference.

| ID | v19 | v20 | gh | Quality v19 → v20 | Quality gh → v20 | Pick vs v19 | Pick vs gh |
|---|---:|---:|---:|---:|---:|---|---|
${questions}

[Session totals](${link(file('3way-summary'))}) · [Tokens, seconds and scores](${link(file('3way-questions'))}) · [v19 reviews](${link(file('v19-reviews'))}) · [gh reviews](${link(file('reviews'))}) · [Build and question fingerprints](${link('study.json')}) · [Procedure](../packages/octocode-benchmark/HARNESS.md#run-the-paid-comparison)`;
}

export function replaceStudy(md, section) {
  const start = '<!-- paid-study -->',
    end = '<!-- /paid-study -->';
  const [before, rest, ...extra] = md.split(start);
  assert(
    rest && !extra.length && !before.includes(end),
    'Missing or duplicate study marker'
  );
  const [, after, ...more] = rest.split(end);
  assert(
    after !== undefined && !more.length,
    'Missing or duplicate closing marker'
  );
  return `${before}${start}\n${section.trim()}\n${end}${after}`;
}
function archive(round) {
  const { nativeSha256, questionsSha256, tables } = report(round);
  const usage = requestUsage(round, tables);
  assert.equal(usage.nativeSha256, nativeSha256);
  assert.equal(usage.questionsSha256, questionsSha256);
  tables['request-usage'] = usage.rows;
  const raw = Object.fromEntries(keys.map(k => [k, asCsv(tables[k])]));
  const profiles = arms.map(arm =>
    JSON.parse(read(join(sessionDir(round, arm), 'metrics.json')))
  );
  const ghVersion = profiles[2].ghVersion;
  assert.match(ghVersion, /^\d+\.\d+\.\d+$/);
  const revision = read(join(round, 'revision')).trim();
  const sha256 = Object.fromEntries(keys.map(k => [k, hash(raw[k])]));
  const prompt = read(join(round, 'questions/Q13.md'));
  const key = read(join(round, 'keys/Q13.md'));
  const q13 = `${prompt.trim()}\n\n## Source checks\n\n${key.trim()}\n`;
  const meta = {
    nativeSha256,
    questionsSha256,
    revision,
    ghVersion,
    agentVersion: profiles[0].agentVersion,
    model: profiles[0].model,
    sha256,
    patchQuestion: hash(q13),
  };
  return { raw, meta, q13 };
}
function saved() {
  const raw = Object.fromEntries(keys.map(k => [k, read(join(dir, file(k)))]));
  const meta = JSON.parse(read(join(dir, 'study.json')));
  const q13 = read(join(dir, 'Q13.md'));
  return { raw, meta, q13 };
}
export function verifySaved(md = read(doc)) {
  const { raw, meta, q13 } = saved();
  assert.equal(hash(q13), meta.patchQuestion);
  const section = renderStudy(raw, meta, meta.nativeSha256);
  assert.equal(replaceStudy(md, section), md, 'Study markdown is stale');
  return meta.nativeSha256;
}
if (import.meta.main) {
  const [flag, round] = process.argv.slice(2);
  const pin = JSON.parse(read(join(dir, '../local-build/run.json'))).native;
  if (flag === '--write' && round) {
    const { raw, meta, q13 } = archive(resolve(round));
    const next = replaceStudy(read(doc), renderStudy(raw, meta, pin));
    mkdirSync(dir, { recursive: true });
    for (const k of keys) writeFileSync(join(dir, file(k)), raw[k]);
    writeFileSync(
      join(dir, 'study.json'),
      `${JSON.stringify(meta, null, 2)}\n`
    );
    writeFileSync(join(dir, 'Q13.md'), q13);
    writeFileSync(doc, next);
  } else assert(flag === '--check' && !round, 'Use --write ROUND or --check');
  assert.equal(
    verifySaved(),
    pin,
    'Study and local benchmark executables differ'
  );
  console.log(
    'Verified all sessions, request counters, pairs, panel totals and the build fingerprint.'
  );
}
