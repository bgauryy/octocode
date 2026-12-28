import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import {
  render,
  rows,
  summarizeControls,
  summarizePerformance,
  updateReport,
} from '../../../packages/octocode-benchmark/scripts/release-report.mjs';

const old = readFileSync(
  new URL(
    '../../../packages/octocode-benchmark/results/tool-efficiency/v20-release-performance.csv',
    import.meta.url
  ),
  'utf8'
);
const csv = `${old
  .trimEnd()
  .split('\n')
  .filter((s, i) => !i || /^github,\d+,\d+,(gh|v19|v20),/.test(s))
  .join('\n')}\n`;
const metadata = text => ({
  rounds: 12,
  validatedReads: 72,
  sha256: { csv: createHash('sha256').update(text).digest('hex') },
});
test('take medians of complete runs, including startup and the worker', () => {
  const results = summarizePerformance(csv, metadata(csv));
  assert.equal(results.v20.wall.toFixed(2), '523.59');
  assert.equal(results.v19.peak.toFixed(2), '104.68');
  assert.equal(results.gh.cpu.toFixed(2), '125.11');
  assert.equal(results.gh.startup, null);
});
test('reject stale, partial, duplicate and corrupted timing rows', () => {
  assert.throws(() => summarizePerformance(csv, metadata(`${csv}x`)), /digest/);
  for (const text of [
    csv.slice(0, csv.lastIndexOf('\n', csv.length - 2)),
    `${csv + csv.split('\n')[1]}\n`,
    csv.replace('405.317167', 'NaN'),
    csv.replace('v19,startup', 'v19,first'),
  ]) {
    assert.throws(() => summarizePerformance(text, metadata(text)));
  }
});
test('a refresh preserves authored sections and rejects ambiguous markers', () => {
  const body =
    'Intro\n<!-- release-benchmark -->\nold\n<!-- /release-benchmark -->\nAfter';
  const fresh = updateReport(body, 'new');
  assert.equal(fresh, body.replace('old', 'new'));
  assert.equal(updateReport(fresh, 'new'), fresh);
  assert.throws(() => updateReport(body + body, 'bad'));
  assert.throws(() => updateReport('No marker', 'bad'));
});

test('local measurements never replace the packaged release', () => {
  const release =
    '<!-- release-benchmark -->\nrelease\n<!-- /release-benchmark -->';
  const block = '<!-- local-benchmark -->\nold\n<!-- /local-benchmark -->';
  const doc = block + release;
  const updated = updateReport(doc, 'current', true);
  assert.equal(updated, block.replace('old', 'current') + release);
  assert.throws(() => updateReport(release, 'current', true));
  assert.throws(() => updateReport(block + doc, 'current', true));
});

test('historical 30-question table reconciles with all three sessions and both blind panels', () => {
  const load = name =>
    rows(
      readFileSync(
        new URL(
          `../../../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-${
            name
          }.csv`,
          import.meta.url
        ),
        'utf8'
      )
    );
  const sessions = load('3way-summary');
  const questions = load('3way-questions');
  const pairs = load('pairs');
  const actions = load('actions');
  assert.equal(
    actions.length,
    sessions
      .filter(s => s.arm !== 'v19')
      .reduce((n, s) => n + Number(s.toolCalls), 0)
  );
  const doc = readFileSync(
    new URL('../../../docs/GH_CLI_VS_OCTOCODE_V20.md', import.meta.url),
    'utf8'
  );
  const table = doc
    .split('### 4. Input and verdicts by question')[1]
    .split('<details>')[0]
    .split('\n')
    .filter(line => /^\| Q\d+ \|/.test(line));
  assert.equal(sessions.length, 3);
  assert.equal(questions.length, 30);
  assert.equal(pairs.length, questions.length);
  assert.equal(table.length, questions.length);
  const total = (rs, key) => rs.reduce((n, r) => n + Number(r[key]), 0);
  for (const arm of ['gh', 'v19', 'v20']) {
    const s = sessions.find(row => row.arm === arm);
    assert.equal(+s.questions, questions.length);
    assert.equal(+s.totalContextInput, total(questions, `${arm}TotalInput`));
    assert.equal(+s.uncachedInput, total(questions, `${arm}Uncached`));
    assert.equal(+s.payloadBytes, total(questions, `${arm}Bytes`));
    assert.equal(
      +s.totalContextInput - Number(s.cachedInput),
      +s.uncachedInput
    );
    assert.equal(+s.firstFresh + Number(s.laterFresh), +s.uncachedInput);
    const hundredths = questions.reduce(
      (n, q) => n + Math.round(100 * q[`${arm}WallS`]),
      0
    );
    assert(Math.abs(hundredths - Math.round(100 * s.turnWallS)) <= 2);
    if (arm !== 'v19') {
      const log = actions.filter(a => a.arm === arm);
      assert.equal(log.length, +s.toolCalls);
      for (const q of questions) {
        const group = log.filter(a => a.question === q.question);
        assert.equal(total(group, 'bytes'), +q[`${arm}Bytes`]);
        assert.equal(new Set(group.map(a => a.action)).size, group.length);
      }
    }
  }
  for (const [i, q] of questions.entries()) {
    assert.equal(q.question, `Q${i + 1}`);
    const d = pairs.find(r => r.question === q.question);
    assert.equal(+d.uncached, +d.firstFresh + Number(d.laterFresh));
    assert.equal(+d.uncached, q.v20Uncached - q.ghUncached);
    const cells = table[i]
      .replaceAll('**', '')
      .replaceAll(',', '')
      .split('|')
      .map(c => c.trim());
    assert.equal(cells[1], q.question);
    assert.deepEqual(cells.slice(3, 8), [
      q.v19Uncached,
      q.v20Uncached,
      q.ghUncached,
      q.v19VsV20Pref,
      q.ghVsV20Pref,
    ]);
  }
  for (const arm of ['gh', 'v19']) {
    const reviews = load(arm === 'gh' ? 'reviews' : 'v19-reviews');
    assert.equal(reviews.length, questions.length * 2);
    for (const q of questions) {
      const panel = reviews.filter(r => r.question === q.question);
      assert.equal(new Set(panel.map(r => r.judge)).size, 2);
      const votes = new Set(panel.map(r => r.winner ?? r.preference));
      assert.equal(
        q[`${arm}VsV20Pref`],
        votes.size === 1 ? [...votes][0] : 'split'
      );
      for (const metric of ['Depth', 'Quality']) {
        assert.equal(total(panel, arm + metric) / 2, +q[arm + metric]);
        assert.equal(
          total(panel, `v20${metric}`) / 2,
          +q[`v20${metric}Vs${arm === 'gh' ? 'Gh' : 'V19'}`]
        );
      }
    }
  }
});

test('published report matches the measured binary, planner and source data', () => {
  const base = new URL(
    '../../../packages/octocode-benchmark/results/tool-efficiency/latest/',
    import.meta.url
  );
  const run = JSON.parse(readFileSync(new URL('run.json', base), 'utf8'));
  const raw = Object.fromEntries(
    ['tools.csv', 'reads.json', 'performance.csv', 'performance.json'].map(
      name => [name, readFileSync(new URL(name, base), 'utf8')]
    )
  );
  const markdown = readFileSync(
    new URL('../../../docs/GH_CLI_VS_OCTOCODE_V20.md', import.meta.url),
    'utf8'
  );
  assert.equal(updateReport(markdown, render(raw, run, run.native)), markdown);
  assert.throws(() => render(raw, run, '0'.repeat(64)), /Native build changed/);
  assert.throws(
    () =>
      render(
        { ...raw, 'tools.csv': raw['tools.csv'].slice(1) },
        run,
        run.native
      ),
    /Stale/
  );
  const stale = structuredClone(run);
  stale.sha256['plan-reads.mjs'] = '0'.repeat(64);
  assert.throws(() => render(raw, stale, run.native), /Stale/);
});

test('each local workload alternates arms and includes the complete cached CLI control', () => {
  const meta = {
    ...metadata(old),
    cachedControlReads: 24,
    validatedLocalCalls: 96,
  };
  const extra = summarizeControls(old, meta);
  assert.equal(extra.cached.wall.toFixed(2), '419.12');
  assert.equal(extra.read.v20.first.wall.toFixed(2), '19.36');
  assert.equal(extra.search.v19.repeat.cpu.toFixed(2), '46.81');
  const bad = old.replace('read,1,1,v19', 'search,1,1,v19');
  assert.throws(() => summarizeControls(bad, { ...meta, ...metadata(bad) }));
  assert.throws(() =>
    summarizeControls(old, { ...meta, validatedLocalCalls: 0 })
  );
});

test('the confirmation uses the same builds, balanced orders and measured medians', () => {
  const root = new URL('../../../', import.meta.url);
  const load = name =>
    readFileSync(
      new URL(
        `packages/octocode-benchmark/results/tool-efficiency/${name}`,
        root
      ),
      'utf8'
    );
  const main = JSON.parse(load('latest/performance.json'));
  const meta = JSON.parse(load('confirmation/performance.json'));
  const samples = load('confirmation/performance.csv');
  for (const key of ['native', 'v19', 'v20', 'gh', 'node', 'raw'])
    assert.equal(meta.sha256[key], main.sha256[key]);
  const totals = summarizePerformance(samples, meta);
  summarizeControls(samples, meta);
  const lines = readFileSync(
    new URL('docs/GH_CLI_VS_OCTOCODE_V20.md', root),
    'utf8'
  ).split('\n');
  for (const [arm, row] of Object.entries(totals)) {
    const values = ['startup', 'first', 'repeat', 'wall', 'cpu', 'peak'].map(
      key => row[key]?.toFixed(1) ?? 'Included'
    );
    assert(lines.includes(`| ${arm} | ${values.join(' | ')} |`));
  }
});

test('paired planner inputs agree with both archived CLI and MCP runs', () => {
  const base = new URL(
    '../../../packages/octocode-benchmark/results/tool-efficiency/',
    import.meta.url
  );
  const read = name => readFileSync(new URL(name, base), 'utf8');
  const inputs = rows(read('paired/read-inputs.csv'));
  const doc = readFileSync(
    new URL('../../../../docs/GH_CLI_VS_OCTOCODE_V20.md', base),
    'utf8'
  );
  assert.deepEqual(
    inputs.map(r => r.plan),
    ['separate', 'previous', 'current']
  );
  for (const [index, folder] of [
    [1, 'swarm-54e41f1b498e/latest'],
    [2, 'latest'],
  ]) {
    const run = JSON.parse(read(`${folder}/run.json`));
    const raw = read(`${folder}/reads.json`);
    assert.equal(
      createHash('sha256').update(raw).digest('hex'),
      run.sha256['reads.json']
    );
    const fixture = JSON.parse(raw);
    assert.equal(fixture.nativeSha256, run.native);
    assert.equal(inputs[index].plannerSha256, run.sha256['plan-reads.mjs']);
    for (const mode of ['cli', 'mcp']) {
      for (const [plan, row] of [
        ['separate', inputs[0]],
        ['grouped', inputs[index]],
      ]) {
        assert.equal(+row.calls, fixture[mode][plan].calls);
        assert.equal(+row.bytes, fixture[mode][plan].inputBytes);
      }
    }
  }
  for (const r of inputs) {
    assert.match(r.inputsSha256, /^[0-9a-f]{64}$/);
    assert.equal(r.gptTokenizerVersion, inputs[0].gptTokenizerVersion);
    assert(Number.isSafeInteger(+r.o200kBaseTokens) && +r.o200kBaseTokens > 0);
    assert(
      doc
        .split('\n')
        .includes(
          `| ${r.plan} | ${r.calls} | ${r.bytes} | ${r.o200kBaseTokens} |`
        )
    );
  }
});
