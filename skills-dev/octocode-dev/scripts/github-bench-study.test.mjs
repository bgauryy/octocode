import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { asCsv } from '../../../packages/octocode-benchmark/scripts/panel-report.mjs';
import { rows } from '../../../packages/octocode-benchmark/scripts/release-report.mjs';
import {
  renderStudy,
  replaceStudy,
  verifySaved,
} from '../../../packages/octocode-benchmark/scripts/study-markdown.mjs';

test('the paid refresh preserves the historical study and requires unique markers', () => {
  const text = 'Title\n<!-- paid-study -->\nold\n<!-- /paid-study -->\nHistory';
  const fresh = replaceStudy(text, 'latest');
  assert.equal(fresh, text.replace('old', 'latest'));
  assert.equal(replaceStudy(fresh, 'latest'), fresh);
  assert.throws(() => replaceStudy(text + text, 'new'));
  assert.throws(() => replaceStudy('Title', 'new'));
});

// The historical panel predates the request ledger. Preserve its real
// per-question totals, with one synthetic request per turn for these tests.
function withRequestFixture(raw) {
  const totals = rows(raw['3way-summary']);
  const turns = rows(raw['3way-questions']);
  const requests = [];
  for (const session of totals) {
    const { arm } = session;
    session.modelRequests = turns.length;
    session.firstFresh = session.uncachedInput;
    session.laterFresh = 0;
    let previousInput = 0;
    for (const [i, turn] of turns.entries()) {
      const input = +turn[`${arm}TotalInput`];
      const uncached = +turn[`${arm}Uncached`];
      const inputIncrease = Math.max(0, input - previousInput);
      const uncachedBeyondIncrease = Math.max(0, uncached - inputIncrease);
      requests.push({
        arm,
        question: turn.question,
        index: 1,
        input,
        cached: input - uncached,
        uncached,
        output: i === 0 ? session.outputTokens : 0,
        previousInput,
        inputIncrease,
        uncachedWithinIncrease: uncached - uncachedBeyondIncrease,
        uncachedBeyondIncrease,
        turnCompactions: i === 0 ? session.compactions : 0,
      });
      previousInput = input;
    }
  }
  raw['3way-summary'] = asCsv(totals);
  raw['request-usage'] = asCsv(requests);
}

function study() {
  const raw = Object.fromEntries(
    ['3way-summary', '3way-questions', 'reviews', 'v19-reviews'].map(k => [
      k,
      readFileSync(
        new URL(
          `../../../packages/octocode-benchmark/results/tool-efficiency/octo-carbon-${k}.csv`,
          import.meta.url
        ),
        'utf8'
      ),
    ])
  );
  const attempts = [
    'question,baseline,judge,accepted,input,cached,uncached,output',
  ];
  for (let i = 1; i <= 30; i++)
    for (const arm of ['v19', 'gh'])
      for (const judge of ['Carbon', 'Neon'])
        attempts.push([`Q${i}`, arm, judge, true, 1, 0, 1, 1].join(','));
  attempts.push('Q1,gh,Carbon,false,,,,');
  raw['panel-costs'] = attempts.join('\n');
  withRequestFixture(raw);
  const sha256 = Object.fromEntries(
    Object.entries(raw).map(([k, s]) => [
      k,
      createHash('sha256').update(s).digest('hex'),
    ])
  );
  const meta = {
    revision: '0'.repeat(40),
    nativeSha256: 'a'.repeat(64),
    questionsSha256: 'a'.repeat(64),
    ghVersion: '2.96.0',
    sha256,
  };
  return { raw, meta };
}

test('audit a full panel, propagate missing usage and refuse stale exports', () => {
  const { raw, meta } = study();
  const section = renderStudy(raw, meta, meta.nativeSha256);
  assert.match(section, /121 attempts/);
  assert.match(section, /1 unaccepted attempt\./);
  assert.match(section, /120 attempts with recorded usage/);
  assert.match(section, /120 uncached input tokens and 120 output tokens/);
  assert.match(section, /total judge usage is unknown/);
  assert.match(section, /octo-carbon-request-usage\.csv/);
  assert.match(section, /Beyond growth/);
  assert.doesNotMatch(section, /NaN|undefined/);
  assert.throws(
    () => renderStudy(raw, meta, 'b'.repeat(64)),
    /binaries differ/
  );
  raw.reviews = raw.reviews.slice(1);
  assert.throws(
    () => renderStudy(raw, meta, meta.nativeSha256),
    /Changed study table/
  );
});

test('pair uncached savings with quality for each question and validate the panel summaries', () => {
  const { raw, meta } = study();
  const render = () => renderStudy(raw, meta, meta.nativeSha256);
  const section = render();
  assert.match(section, /Total input including cache/);
  assert.match(section, /\| v19 \| 354,351 \| 25 \| 22 \|/);
  assert.match(section, /\| GitHub CLI \| 337,478 \| 20 \| 18 \|/);
  const original = raw['3way-summary'];
  for (const key of [
    'ghPanelDepth',
    'v19PanelUnanimousSupport',
    'ghPanelUnanimousWins',
  ]) {
    const totals = rows(original);
    totals.find(row => row.arm === 'v20')[key]++;
    raw['3way-summary'] = asCsv(totals);
    meta.sha256['3way-summary'] = createHash('sha256')
      .update(raw['3way-summary'])
      .digest('hex');
    assert.throws(render, /Panel/);
  }
});

test('reject missing, stale and rehashed but inconsistent request ledgers', () => {
  const { raw, meta } = study();
  const render = () => renderStudy(raw, meta, meta.nativeSha256);
  const ledger = raw['request-usage'];
  delete raw['request-usage'];
  assert.throws(render, /request-usage/);
  raw['request-usage'] = ledger.trimEnd();
  assert.throws(render, /Changed study table/);
  for (const mutate of [
    r => r.pop(),
    r => r.reverse(),
    r => (r[0].input = ''),
    r => r[0].output++,
    r => r[1].index++,
    r => (r[1].previousInput = 0),
    r => r[1].turnCompactions++,
    r => r[1].uncachedBeyondIncrease++,
    r => r[1].uncachedWithinIncrease++,
  ]) {
    const requests = rows(ledger);
    mutate(requests);
    raw['request-usage'] = asCsv(requests);
    meta.sha256['request-usage'] = createHash('sha256')
      .update(raw['request-usage'])
      .digest('hex');
    assert.throws(render);
  }
});

test('the latest agent study uses the exact binary measured by the local suite', () => {
  const run = JSON.parse(
    readFileSync(
      new URL(
        '../../../packages/octocode-benchmark/results/tool-efficiency/local-build/run.json',
        import.meta.url
      ),
      'utf8'
    )
  );
  assert.equal(verifySaved(), run.native);
});
