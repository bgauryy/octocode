import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import {
  judges,
  sessionDir,
} from '../../../packages/octocode-benchmark/scripts/blind-panel.mjs';
import { asCsv } from '../../../packages/octocode-benchmark/scripts/panel-report.mjs';
import { requestUsage } from '../../../packages/octocode-benchmark/scripts/request-usage.mjs';

const script = join(
  import.meta.dirname,
  '../../../packages/octocode-benchmark/scripts/request-usage.mjs'
);
const write = (path, data) => writeFileSync(path, JSON.stringify(data));

function fixture(t) {
  const root = join(import.meta.dirname, '../../../.octocode/tmp/token');
  mkdirSync(root, { recursive: true });
  const round = mkdtempSync(join(root, 'usage-'));
  t.after(() => rmSync(round, { recursive: true, force: true }));
  const sha256 = 'a'.repeat(64);
  write(join(round, 'build.json'), { sha256 });
  const turns = [
    {
      id: 'Q1',
      input: 24,
      cached: 8,
      uncached: 16,
      output: 3,
      firstInput: 10,
      firstCached: 0,
      firstFresh: 10,
      laterFresh: 6,
      requests: [
        { input: 10, cached: 0, output: 1 },
        { input: 14, cached: 8, output: 2 },
      ],
      actions: [],
      wallMs: 5,
      compactions: 0,
    },
    {
      id: 'Q2',
      input: 24,
      cached: 9,
      uncached: 15,
      output: 3,
      firstInput: 8,
      firstCached: 0,
      firstFresh: 8,
      laterFresh: 7,
      requests: [
        { input: 8, cached: 0, output: 2 },
        { input: 16, cached: 9, output: 1 },
      ],
      actions: [],
      wallMs: 5,
      compactions: 1,
    },
  ];
  const tables = {
    '3way-questions': turns.map(turn => ({ question: turn.id })),
    '3way-summary': [],
  };
  const events = turns.flatMap(({ id, requests }) =>
    requests.map(usage => ({ type: 'message_end', id, usage }))
  );
  events.push(
    { type: 'compaction_end', id: 'Q2' },
    { type: 'tool_execution_end', args: { command: 'private' } }
  );
  for (const role of ['gh', 'v19', 'v20']) {
    const session = {
      role,
      id: '--session',
      model: judges[0],
      questionsSha256: 'b'.repeat(64),
      startupMs: 1,
      wallMs: 11,
      turns,
      completed: true,
      exit: 0,
      private: 'never disclose',
    };
    if (role === 'v20') session.nativeSha256 = sha256;
    if (role === 'v19') session.packageVersion = '19.1.0';
    const dir = sessionDir(round, role);
    mkdirSync(dir, { recursive: true });
    write(join(dir, 'metrics.json'), session);
    for (const [i, turn] of turns.entries()) {
      write(join(dir, `${turn.id}.json`), turn);
      tables['3way-questions'][i][`${role}TotalInput`] = turn.input;
      tables['3way-questions'][i][`${role}Uncached`] = turn.uncached;
    }
    writeFileSync(
      join(dir, 'events.jsonl'),
      events.map(e => JSON.stringify(e)).join('\n')
    );
    tables['3way-summary'].push({
      arm: role,
      questions: 2,
      modelRequests: 4,
      totalContextInput: 48,
      cachedInput: 17,
      uncachedInput: 31,
      firstFresh: 18,
      laterFresh: 13,
      outputTokens: 6,
      compactions: 1,
    });
  }
  return { round, tables, events };
}

test('account across questions and reset at the next arm, without inferring cache misses', t => {
  const { round, tables } = fixture(t);
  const { rows, totals } = requestUsage(round, tables);
  assert.equal(rows.length, 12);
  for (const arm of ['gh', 'v19', 'v20']) {
    const requests = rows.filter(r => r.arm === arm);
    assert.deepEqual(
      requests.map(r => r.index),
      [1, 2, 1, 2]
    );
    assert.deepEqual(
      requests.map(r => r.previousInput),
      [0, 10, 14, 8]
    );
    assert.deepEqual(
      requests.map(r => r.inputIncrease),
      [10, 4, 0, 8]
    );
    assert.deepEqual(
      requests.map(r => r.uncachedWithinIncrease),
      [10, 4, 0, 7]
    );
    assert.deepEqual(
      requests.map(r => r.uncachedBeyondIncrease),
      [0, 2, 8, 0]
    );
    assert.deepEqual(
      requests.map(r => r.turnCompactions),
      [0, null, 1, null]
    );
    assert.equal(totals[arm].uncachedWithinIncrease, 21);
    assert.equal(totals[arm].uncachedBeyondIncrease, 10);
    assert.equal(totals[arm].uncached, 31);
  }
});

test('detect reordered, inconsistent and incomplete request evidence even when totals agree', t => {
  const { round, tables, events } = fixture(t);
  const broken = structuredClone(tables);
  broken['3way-questions'][1].v20Uncached++;
  assert.throws(() => requestUsage(round, broken), /question/i);
  tables['3way-summary'][0].firstFresh++;
  assert.throws(() => requestUsage(round, tables), /summary/i);
  const dir = sessionDir(round, 'v19');
  const trace = join(dir, 'events.jsonl');
  for (const bad of [
    [events[1], events[0], ...events.slice(2)],
    events.slice(0, 4),
    events.slice(1),
  ]) {
    writeFileSync(trace, bad.map(e => JSON.stringify(e)).join('\n'));
    assert.throws(() => requestUsage(round), /event/i);
  }
  writeFileSync(trace, '{"sentinel":"private evidence"');
  assert.throws(
    () => requestUsage(round),
    err =>
      /Malformed/.test(err.message) && !/sentinel|evidence/.test(err.message)
  );
});

test('cross-check archived turn files, session measurements and native pin', t => {
  const { round } = fixture(t);
  const dir = sessionDir(round, 'v20');
  const file = join(dir, 'metrics.json');
  const original = JSON.parse(readFileSync(file));
  for (const change of [
    m => m.turns[0].requests[0].input++,
    m => (m.role = 'v19'),
    m => (m.nativeSha256 = 'e'.repeat(64)),
    m => (m.questionsSha256 = '1'.repeat(64)),
    m => (m.completed = false),
  ]) {
    const changed = structuredClone(original);
    change(changed);
    write(file, changed);
    assert.throws(() => requestUsage(round));
  }
  write(file, original);
  write(join(dir, 'Q1.json'), { ...original.turns[0], input: 0 });
  assert.throws(() => requestUsage(round), /turn/i);
});

test('CLI validates public CSVs when present and exports only safe labels and counters', t => {
  const { round, tables } = fixture(t);
  const out = join(round, 'out');
  mkdirSync(out);
  for (const [key, table] of Object.entries(tables))
    writeFileSync(join(out, `octo-carbon-${key}.csv`), asCsv(table));
  const result = execFileSync(process.execPath, [script, round, '--out', out], {
    encoding: 'utf8',
  });
  const csv = readFileSync(join(out, 'octo-carbon-request-usage.csv'), 'utf8');
  assert.equal(csv.trim().split('\n').length, 13);
  assert.doesNotMatch(result + csv, /private|never disclose|token|usage-/);
  assert.equal(JSON.parse(result).totals.v20.uncached, 31);
});
