// Offline only. node request-usage.mjs ROUND --out DIR
// Compare adjacent request sizes in the same conversation, including across
// questions. Growth cannot identify shared prefixes or explain cache behavior.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { isDeepStrictEqual, parseArgs } from 'node:util';
import { baselines, judges, sessionDir } from './blind-panel.mjs';
import { compareSessions } from './compare.mjs';
import { asCsv } from './panel-report.mjs';
import { rows as parseCsv } from './release-report.mjs';

const arms = [...baselines, 'v20'];
const read = path => readFileSync(path, 'utf8');
function decode(text) {
  try {
    return JSON.parse(text);
  } catch {
    throw Error('Malformed private study data');
  }
}

// Reconcile the measured sequence with the event stream independently of
// the turn totals. Neither prompts nor tool outputs are included in the CSV.
function verifyEvents(dir, turns) {
  const requests = [];
  const compactions = new Map(turns.map(t => [t.id, 0]));
  for (const line of read(join(dir, 'events.jsonl')).split('\n')) {
    if (!line.trim()) continue;
    const { type, id, usage } = decode(line);
    if (type === 'message_end') requests.push({ id, usage });
    if (type === 'compaction_end') {
      if (!compactions.has(id)) throw Error('Unknown compaction event');
      compactions.set(id, compactions.get(id) + 1);
    }
  }
  const expected = turns.flatMap(t =>
    t.requests.map(usage => ({ id: t.id, usage }))
  );
  if (
    !isDeepStrictEqual(requests, expected) ||
    turns.some(t => compactions.get(t.id) !== t.compactions)
  )
    throw Error('Request or compaction events disagree with metrics');
}

// compareSessions checks each request, the first/follow-up split, numeric
// counters, completion, host/model identity and the ordered question digest.
function load(round) {
  const sessions = {};
  const totals = {};
  for (const arm of arms) {
    const session = decode(read(join(sessionDir(round, arm), 'metrics.json')));
    if (session.role !== arm || session.model !== judges[0])
      throw Error('Unexpected research model or arm');
    sessions[arm] = session;
  }
  for (const arm of baselines) {
    const { before, after } = compareSessions(sessions[arm], sessions.v20);
    totals[arm] = before;
    totals.v20 = after;
  }
  const { nativeSha256, questionsSha256 } = sessions.v20;
  if (
    !nativeSha256 ||
    nativeSha256 !== decode(read(join(round, 'build.json'))).sha256 ||
    !questionsSha256 ||
    sessions.v19.packageVersion !== '19.1.0'
  )
    throw Error('Missing or inconsistent build or question identity');
  return { sessions, totals, nativeSha256, questionsSha256 };
}

function verifyTables(tables, arm, turns, total) {
  const questions = tables['3way-questions'];
  const summary = tables['3way-summary'];
  if (
    questions.length !== turns.length ||
    turns.some((t, i) => {
      const row = questions[i];
      return (
        row.question !== t.id ||
        String(t.input) !== String(row[`${arm}TotalInput`]) ||
        String(t.uncached) !== String(row[`${arm}Uncached`])
      );
    })
  )
    throw Error('Request totals disagree with the question table');
  const row = summary.find(r => r.arm === arm);
  const expected = {
    questions: turns.length,
    modelRequests: total.requests,
    totalContextInput: total.input,
    cachedInput: total.cached,
    uncachedInput: total.uncached,
    outputTokens: total.output,
    firstFresh: total.firstFresh,
    laterFresh: total.laterFresh,
    compactions: total.compactions,
  };
  if (
    summary.length !== arms.length ||
    !row ||
    Object.entries(expected).some(([key, n]) => String(row[key]) !== String(n))
  )
    throw Error('Request totals disagree with the summary table');
}

export function requestUsage(round, tables) {
  const { sessions, totals, nativeSha256, questionsSha256 } = load(round);
  const rows = [];
  for (const arm of arms) {
    const { turns } = sessions[arm];
    const dir = sessionDir(round, arm);
    const total = totals[arm];
    if (tables) verifyTables(tables, arm, turns, total);
    verifyEvents(dir, turns);
    total.uncachedWithinIncrease = 0;
    total.uncachedBeyondIncrease = 0;
    let previousInput = 0;
    for (const turn of turns) {
      const question = turn.id;
      if (
        !/^Q[1-9]\d*$/.test(question) ||
        !isDeepStrictEqual(turn, decode(read(join(dir, `${question}.json`))))
      )
        throw Error('Invalid question ID or inconsistent turn data');
      for (const [i, { input, cached, output }] of turn.requests.entries()) {
        const uncached = input - cached;
        const inputIncrease = Math.max(0, input - previousInput);
        const uncachedWithinIncrease = Math.min(uncached, inputIncrease);
        const uncachedBeyondIncrease = uncached - uncachedWithinIncrease;
        rows.push({
          arm,
          question,
          index: i + 1,
          input,
          cached,
          uncached,
          output,
          previousInput,
          inputIncrease,
          uncachedWithinIncrease,
          uncachedBeyondIncrease,
          // Count once per turn. No ordering within the turn is implied.
          turnCompactions: i === 0 ? turn.compactions : null,
        });
        total.uncachedWithinIncrease += uncachedWithinIncrease;
        total.uncachedBeyondIncrease += uncachedBeyondIncrease;
        previousInput = input;
      }
    }
    if (
      total.uncachedWithinIncrease + total.uncachedBeyondIncrease !==
      total.uncached
    )
      throw Error('Request accounting does not reconcile');
  }
  return { rows, nativeSha256, questionsSha256, totals };
}

if (import.meta.main) {
  const {
    positionals,
    values: { out },
  } = parseArgs({
    allowPositionals: true,
    options: { out: { type: 'string' } },
  });
  if (positionals.length !== 1 || !out)
    throw Error('Usage: node request-usage.mjs ROUND --out DIR');
  const tables = {};
  for (const key of ['3way-questions', '3way-summary']) {
    const path = join(out, `octo-carbon-${key}.csv`);
    if (existsSync(path)) tables[key] = parseCsv(read(path));
  }
  const n = Object.keys(tables).length;
  if (n === 1) throw Error('Supply both question and summary CSVs or neither');
  const { rows, ...meta } = requestUsage(
    positionals[0],
    n ? tables : undefined
  );
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, 'octo-carbon-request-usage.csv'), asCsv(rows), {
    flag: 'wx',
  });
  console.log(JSON.stringify({ ...meta, checkedTables: Boolean(n) }));
}
