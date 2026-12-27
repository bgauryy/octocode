// Offline only. node panel-report.mjs ROUND NEW_OUTPUT_DIRECTORY
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { baselines, judges, readPanel, sessionDir } from './blind-panel.mjs';
import { compareSessions } from './compare.mjs';

const arms = [...baselines, 'v20'];
const read = path => readFileSync(path, 'utf8');
const json = path => JSON.parse(read(path));
const sum = items => items.reduce((s, n) => s + n, 0);
const mean = items => +(sum(items) / items.length).toFixed(4);
const seconds = ms => +(ms / 1000).toFixed(2);
const pct = (n, total) => (total ? +((100 * n) / total).toFixed(2) : '');
const label = model => (model === judges[0] ? 'Carbon' : 'Neon');

function unblind({ score, x, y, arm, model, id }) {
  const winner =
    score.preference === 'tie' ? 'tie' : score.preference === 'X' ? x : y;
  return {
    question: id,
    judge: model,
    xArm: x,
    arm,
    winner,
    [x]: score.X,
    [y]: score.Y,
  };
}

function pair(rows) {
  if (rows.length !== 2 || rows[0].xArm === rows[1].xArm)
    throw Error('Expected two reversed judgments');
  const [a, b] = rows;
  const result = { preference: a.winner === b.winner ? a.winner : 'split' };
  for (const arm of [a.arm, 'v20']) {
    result[arm] = {
      quality: (a[arm].quality + b[arm].quality) / 2,
      depth: (a[arm].depth + b[arm].depth) / 2,
      supported: a[arm].supported && b[arm].supported,
    };
  }
  return result;
}

function grades(arm, pairs) {
  const result = {};
  for (const panel of baselines) {
    const applicable = arm === 'v20' || arm === panel;
    const rows = pairs.map(p => p[panel]);
    for (const key of ['quality', 'depth']) {
      result[`${panel}Panel${key[0].toUpperCase()}${key.slice(1)}`] = applicable
        ? mean(rows.map(row => row[arm][key]))
        : '-';
    }
    result[`${panel}PanelUnanimousSupport`] = applicable
      ? rows.filter(row => row[arm].supported).length
      : '-';
    result[`${panel}PanelUnanimousWins`] = applicable
      ? rows.filter(row => row.preference === arm).length
      : '-';
  }
  return result;
}

// Historical estimate, not a count of API requests. Only count commands in
// tool arguments, never in output text. Reconcile the events with the profile.
function subqueries(dir, arm, turns) {
  const counts = new Map(turns.map(t => [t.id, t.actions.length]));
  let n = 0;
  for (const line of read(join(dir, 'events.jsonl')).split('\n')) {
    if (!line.includes('tool_execution_end')) continue;
    const event = JSON.parse(line);
    if (event.type !== 'tool_execution_end') continue;
    const { id, args } = event;
    if (!counts.get(id)) throw Error('Unexpected tool event');
    counts.set(id, counts.get(id) - 1);
    n +=
      arm === 'gh'
        ? (args?.command?.match(/\bgh\s+/g)?.length ?? 1)
        : Array.isArray(args?.queries)
          ? args.queries.length
          : 1;
  }
  if ([...counts.values()].some(Boolean)) throw Error('Missing tool events');
  return n;
}

function summary(dir, session, totals, pairs) {
  const { turns, role: arm } = session;
  const durations = turns.map(t => t.wallMs).sort((a, b) => a - b);
  const n = turns.length;
  const middle =
    (durations[Math.floor((n - 1) / 2)] + durations[Math.floor(n / 2)]) / 2;
  const actions = turns.flatMap(t => t.actions);
  // The historical table counts actions with errors once, excluding a bare
  // nonJson diagnostic (restored text is not proof of a failed tool call).
  const errors = actions.filter(a => a.errors && a.codes !== 'nonJson').length;
  return {
    arm,
    questions: n,
    totalContextInput: totals.input,
    cachedInput: totals.cached,
    cacheHitPct: pct(totals.cached, totals.input),
    uncachedInput: totals.uncached,
    firstFresh: totals.firstFresh,
    laterFresh: totals.laterFresh,
    outputTokens: totals.output,
    avgContextPerRequest: Math.round(totals.input / totals.requests),
    modelRequests: totals.requests,
    toolCalls: totals.actions,
    subQueriesOrInvocations: subqueries(dir, arm, turns),
    payloadBytes: totals.bytes,
    failedTurns: 0,
    genuineErrors: errors,
    errorRatePct: pct(errors, totals.actions),
    contextTrimmedCalls: totals.trimmed,
    compactions: totals.compactions,
    turnWallS: seconds(sum(durations)),
    sessionWallS: seconds(totals.wallMs),
    startupS: totals.startupMs / 1000,
    minWallS: seconds(durations[0]),
    medianWallS: seconds(middle),
    meanWallS: seconds(sum(durations) / n),
    p95WallS: seconds(durations[Math.ceil(0.95 * n) - 1]),
    maxWallS: seconds(durations.at(-1)),
    ...grades(arm, pairs),
    deliveredBytes: totals.deliveredBytes,
  };
}

function questionRow(sessions, i, { gh, v19, id }) {
  const row = { question: id };
  const turns = arms.map(arm => sessions[arm].turns[i]);
  for (const [suffix, get] of [
    ['TotalInput', t => t.input],
    ['Uncached', t => t.uncached],
    ['Bytes', t => sum(t.actions.map(a => a.bytes))],
    ['WallS', t => seconds(t.wallMs)],
  ])
    arms.forEach((arm, j) => {
      row[arm + suffix] = get(turns[j]);
    });
  return {
    ...row,
    ghVsV20Pref: gh.preference,
    v19VsV20Pref: v19.preference,
    ghQuality: gh.gh.quality,
    v20QualityVsGh: gh.v20.quality,
    ghDepth: gh.gh.depth,
    v20DepthVsGh: gh.v20.depth,
    v19Quality: v19.v19.quality,
    v20QualityVsV19: v19.v20.quality,
    v19Depth: v19.v19.depth,
    v20DepthVsV19: v19.v20.depth,
  };
}

function costRows({ id, model, arm, attempts }) {
  return attempts.map((meta, index) => {
    const row = {
      question: id,
      baseline: arm,
      judge: label(model),
      attempt: index + 1,
      accepted: index === attempts.length - 1,
    };
    for (const key of ['input', 'cached', 'uncached', 'output', 'wallMs']) {
      const n = meta?.[key];
      if (n != null && (!Number.isSafeInteger(n) || n < 0))
        throw Error('Invalid judge counters');
      row[key] = n ?? null;
    }
    return row;
  });
}

export function report(round) {
  const sessions = Object.fromEntries(
    arms.map(arm => [arm, json(join(sessionDir(round, arm), 'metrics.json'))])
  );
  const totals = {};
  for (const arm of baselines) {
    const { before, after } = compareSessions(sessions[arm], sessions.v20);
    totals[arm] = before;
    totals.v20 = after;
  }
  const { nativeSha256, questionsSha256, turns } = sessions.v20;
  if (
    !nativeSha256 ||
    nativeSha256 !== json(join(round, 'build.json')).sha256 ||
    sessions.v19.packageVersion !== '19.1.0'
  )
    throw Error('Missing or mismatched build identity');
  const questions = turns.map(({ id }) => ({
    id,
    text: read(join(round, 'questions', `${id}.md`)),
  }));
  const hash = createHash('sha256')
    .update(JSON.stringify(questions))
    .digest('hex');
  if (hash !== questionsSha256)
    throw Error('Question file or ordering changed');
  for (const arm of arms) {
    const profile = sessions[arm];
    if (profile.model !== judges[0] || profile.role !== arm)
      throw Error('Unexpected research model or arm');
    for (const turn of profile.turns) {
      if (
        !isDeepStrictEqual(
          turn,
          json(join(sessionDir(round, arm), `${turn.id}.json`))
        )
      )
        throw Error('Turn data disagrees with session profile');
    }
  }
  const panel = readPanel(round);
  if (panel.length !== questions.length * baselines.length * judges.length)
    throw Error('Question and review counts disagree');
  const reviews = panel.map(unblind);
  const forArm = arm => reviews.filter(r => r.arm === arm);
  const pairs = questions.map(({ id }) => ({
    id,
    ...Object.fromEntries(
      baselines.map(arm => [
        arm,
        pair(forArm(arm).filter(row => row.question === id)),
      ])
    ),
  }));
  const tables = {
    '3way-summary': arms.map(arm =>
      summary(sessionDir(round, arm), sessions[arm], totals[arm], pairs)
    ),
    '3way-questions': pairs.map((p, i) => questionRow(sessions, i, p)),
    reviews: forArm('gh').map(({ question, judge, gh, v20, winner }) => ({
      model: 'Carbon',
      question,
      judge: label(judge),
      ghQuality: gh.quality,
      v20Quality: v20.quality,
      ghDepth: gh.depth,
      v20Depth: v20.depth,
      ghSupported: Number(gh.supported),
      v20Supported: Number(v20.supported),
      preference: winner,
    })),
    'v19-reviews': forArm('v19').map(
      ({ question, judge, xArm, v19, v20, winner }) => ({
        question,
        judge,
        xArm,
        v19Quality: v19.quality,
        v20Quality: v20.quality,
        v19Depth: v19.depth,
        v20Depth: v20.depth,
        v19Supported: v19.supported,
        v20Supported: v20.supported,
        winner,
      })
    ),
    'panel-costs': panel.flatMap(costRows),
  };
  return { nativeSha256, questionsSha256, tables };
}

export function asCsv(rows) {
  // Cells are counters, booleans, validated question IDs or fixed labels.
  return `${[Object.keys(rows[0]), ...rows.map(row => Object.values(row))]
    .map(row => row.join(','))
    .join('\n')}\n`;
}

if (import.meta.main) {
  const [round, output] = process.argv.slice(2);
  if (!round || !output)
    throw Error('Usage: node panel-report.mjs ROUND OUTPUT_DIRECTORY');
  const { nativeSha256, questionsSha256, tables } = report(round);
  mkdirSync(output, { recursive: true });
  for (const [name, rows] of Object.entries(tables)) {
    writeFileSync(join(output, `octo-carbon-${name}.csv`), asCsv(rows), {
      flag: 'wx',
    });
  }
  console.log(
    JSON.stringify({
      nativeSha256,
      questionsSha256,
      counts: Object.fromEntries(
        Object.entries(tables).map(([k, v]) => [k, v.length])
      ),
    })
  );
}
