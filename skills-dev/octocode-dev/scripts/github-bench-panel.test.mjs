import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { test } from 'node:test';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  writeFileSync,
  rmSync,
} from 'node:fs';
import { join } from 'node:path';
import { setImmediate } from 'node:timers/promises';
import { report } from '../../../packages/octocode-benchmark/scripts/panel-report.mjs';
import {
  modelDir,
  judges,
  makeOrder,
  runPanel,
  parseScore,
  readPanel,
} from '../../../packages/octocode-benchmark/scripts/blind-panel.mjs';

const side = { quality: 8, depth: 4, supported: false };
const score = {
  X: side,
  Y: { quality: 9, depth: 5, supported: true },
  preference: 'Y',
};

test('accept only valid final scores and keep earlier explanations out of scoring', () => {
  assert.deepEqual(
    parseScore(`reason\n\`\`\`json\n${JSON.stringify(score, null, 2)}\n\`\`\``),
    score
  );
  for (const bad of [{ quality: 11 }, { depth: -1 }, { supported: 'false' }])
    assert.throws(() =>
      parseScore(JSON.stringify({ ...score, X: { ...side, ...bad } }))
    );
  assert.throws(() => parseScore(`${JSON.stringify(score)}\nchanged my mind`));
});

test('balance X by question in each comparison', () => {
  const ids = Array.from({ length: 30 }, (_, i) => `Q${i + 1}`);
  const order = makeOrder(ids);
  for (const arm of ['gh', 'v19']) {
    const first = Object.values(order[arm]);
    assert.equal(first.filter(x => x === arm).length, ids.length / 2);
    assert.equal(first.filter(x => x === 'v20').length, ids.length / 2);
  }
});

test('never bill a judge for an unpaired answer or silently retry missing results', async t => {
  const round = fixture(t);
  const folder = join(round, modelDir(judges[0]), 'v20/session');
  rmSync(join(folder, 'Q2.json'));
  let calls = 0;
  const launch = ({ id }) => {
    assert.equal(id, 'Q1');
    calls++;
  };
  await assert.rejects(runPanel(round, { launch, jobs: 1 }), /Incomplete/);
  assert.equal(calls, 4);
  assert.throws(() => readPanel(round), /incomplete/);
});

function fixture(t) {
  const tmp = join(import.meta.dirname, '../../../.octocode/tmp/judge-swarm');
  mkdirSync(tmp, { recursive: true });
  const round = mkdtempSync(join(tmp, 'panel-'));
  t.after(() => rmSync(round, { recursive: true, force: true }));
  const folders = [
    'questions',
    'keys',
    ...['gh', 'v19', 'v20'].map(arm =>
      join(modelDir(judges[0]), arm, 'session')
    ),
  ];
  for (const name of folders) {
    const dir = join(round, name);
    mkdirSync(dir, { recursive: true });
    for (const id of ['Q1', 'Q2']) {
      writeFileSync(join(dir, `${id}.md`), 'synthetic answer');
      if (name.endsWith('session'))
        writeFileSync(join(dir, `${id}.json`), JSON.stringify({ id }));
    }
  }
  return round;
}

async function completedPanel(t) {
  const round = fixture(t);
  const active = new Set();
  const tasks = [];
  const launch = async ({ dir, model, id, paths }) => {
    assert(!active.has(model));
    active.add(model);
    await setImmediate();
    tasks.push({ id, model, paths });
    active.delete(model);
    const out = join(dir, modelDir(model), 'judge', id);
    mkdirSync(out, { recursive: true });
    writeFileSync(join(out, 'answer.md'), JSON.stringify(score));
    writeFileSync(
      join(out, 'metrics.json'),
      JSON.stringify({
        role: 'judge',
        model,
        id,
        completed: true,
        exit: 0,
        actions: [],
      })
    );
  };
  await runPanel(round, { launch, jobs: 2, watch: true });
  return { round, launch, tasks };
}

test('reverse the two answers, bound concurrent workers, resume without charging twice', async t => {
  const { round, tasks, launch } = await completedPanel(t);
  await runPanel(round, { launch, jobs: 2, watch: true });
  assert.equal(tasks.length, 8);
  for (const { id, paths } of tasks) {
    assert(
      tasks.some(
        task =>
          task.id === id &&
          task.paths[0] === paths[1] &&
          task.paths[1] === paths[0]
      )
    );
  }
  assert.equal(readPanel(round).length, tasks.length);
});

test('write numeric and categorical measurements without answers or commands', async t => {
  const { round } = await completedPanel(t);
  const profiles = profilesFor(round);
  const { tables } = report(round);
  const summary = tables['3way-summary'];
  assert.equal(summary.length, 3);
  for (const row of summary) {
    assert.equal(row.totalContextInput, 200);
    assert.equal(row.uncachedInput, 80);
    assert.equal(row.payloadBytes, 40);
    assert.equal(row.deliveredBytes, 32);
    assert.equal(row.subQueriesOrInvocations, 4);
    assert.equal(row.contextTrimmedCalls, 2);
    assert.equal(row.medianWallS, 1.5);
    assert.equal(row.p95WallS, 2);
    assert.equal(row.ghPanelQuality, row.arm === 'v19' ? '-' : 8.5);
  }
  assert.equal(tables['3way-questions'][0].ghVsV20Pref, 'split');
  assert.equal(tables['panel-costs'].length, 8);
  assert.equal(tables.reviews.length, 4);
  assert.ok(!JSON.stringify(tables).includes('synthetic'));
  const csv = join(round, 'csv');
  const script = join(
    import.meta.dirname,
    '../../../packages/octocode-benchmark/scripts/panel-report.mjs'
  );
  const output = JSON.parse(
    execFileSync(process.execPath, [script, round, csv], { encoding: 'utf8' })
  );
  assert.equal(output.nativeSha256, profiles.v20.nativeSha256);
  for (const [name, rows] of Object.entries(tables)) {
    const text = readFileSync(join(csv, `octo-carbon-${name}.csv`), 'utf8');
    assert.ok(!text.includes('synthetic'));
    assert.equal(text.trim().split('\n').length, rows.length + 1);
    assert.equal(output.counts[name], rows.length);
  }
});

test('preserve the first failed attempt in the usage ledger when resuming', async t => {
  const { round, tasks, launch } = await completedPanel(t);
  profilesFor(round);
  // A malformed result is retried once on explicit resume. Its original
  // attempt still contributes to the judge usage ledger.
  const first = readPanel(round)[0];
  writeFileSync(
    join(
      first.root,
      '0',
      modelDir(first.model),
      'judge',
      first.id,
      'answer.md'
    ),
    'not a verdict'
  );
  assert.throws(() => report(round), /incomplete/i);
  await runPanel(round, { launch });
  assert.equal(tasks.length, 9);
  const ledger = report(round).tables['panel-costs'];
  assert.equal(ledger.length, 9);
  assert.equal(ledger.filter(attempt => attempt.accepted).length, 8);
});

test('reject changed inputs, mismatched builds and inconsistent request totals', async t => {
  const { round } = await completedPanel(t);
  const profiles = profilesFor(round);
  writeFileSync(
    join(round, 'build.json'),
    JSON.stringify({ sha256: 'b'.repeat(64) })
  );
  assert.throws(() => report(round), /build/i);
  writeFileSync(
    join(round, 'build.json'),
    JSON.stringify({ sha256: profiles.v20.nativeSha256 })
  );
  profiles.gh.turns[0].requests[0].input++;
  writeFileSync(
    join(round, modelDir(judges[0]), 'gh/session/metrics.json'),
    JSON.stringify(profiles.gh)
  );
  assert.throws(() => report(round), /request/i);
  writeFileSync(join(round, 'keys/Q1.md'), 'changed evidence');
  assert.throws(() => readPanel(round), /changed/i);
});

function profilesFor(round) {
  const turns = ['Q1', 'Q2'].map((id, index) => ({
    id,
    requests: [{ input: 100, cached: 60, output: 7 }],
    input: 100,
    cached: 60,
    uncached: 40,
    firstInput: 100,
    firstCached: 60,
    firstFresh: 40,
    laterFresh: 0,
    output: 7,
    compactions: 0,
    wallMs: (index + 1) * 1000,
    actions: [{ bytes: 20, deliveredBytes: 16, trimmed: true, errors: 0 }],
  }));
  const questions = turns.map(({ id }) => ({ id, text: 'synthetic answer' }));
  const questionsSha256 = createHash('sha256')
    .update(JSON.stringify(questions))
    .digest('hex');
  const profiles = {};
  const sha256 = 'a'.repeat(64);
  writeFileSync(join(round, 'build.json'), JSON.stringify({ sha256 }));
  for (const role of ['gh', 'v19', 'v20']) {
    const dir = join(round, modelDir(judges[0]), role, 'session');
    const profile = {
      id: '--session',
      model: judges[0],
      role,
      completed: true,
      exit: 0,
      startupMs: 500,
      wallMs: 3500,
      questionsSha256,
      turns,
    };
    if (role === 'v20') profile.nativeSha256 = sha256;
    if (role === 'v19') profile.packageVersion = '19.1.0';
    writeFileSync(join(dir, 'metrics.json'), JSON.stringify(profile));
    for (const turn of turns)
      writeFileSync(join(dir, `${turn.id}.json`), JSON.stringify(turn));
    writeFileSync(
      join(dir, 'events.jsonl'),
      turns
        .map(({ id }) =>
          JSON.stringify({
            id,
            type: 'tool_execution_end',
            args: {
              command: 'gh api synthetic && gh api synthetic',
              queries: [{}, {}],
            },
          })
        )
        .join('\n')
    );
    profiles[role] = profile;
  }
  return profiles;
}
