// Offline only. Neither commands nor answer text belong in a session comparison.
import { readFileSync } from 'node:fs';
import { splitUsage } from './metrics.mjs';

function count(value) {
  if (!Number.isSafeInteger(value) || value < 0)
    throw Error('Invalid session measurement');
  return value;
}

function sum(rows, key) {
  let total = 0;
  for (const row of rows) {
    if (row[key] == null) return null;
    total = count(total + count(row[key]));
  }
  return total;
}

function measureTurn(turn) {
  const { requests, actions } = turn;
  if (!Array.isArray(requests) || !Array.isArray(actions))
    throw Error('Expected request and action records');
  const split = splitUsage(turn, requests);
  if (
    turn.uncached !== turn.input - turn.cached ||
    ['firstInput', 'firstCached', 'firstFresh', 'laterFresh'].some(
      key => split[key] !== turn[key]
    )
  )
    throw Error('Inconsistent opening or follow-up counters');
  return {
    input: count(turn.input),
    cached: count(turn.cached),
    uncached: count(turn.uncached),
    firstFresh: split.firstFresh,
    laterFresh: split.laterFresh,
    output: count(turn.output),
    requests: requests.length,
    actions: actions.length,
    bytes: count(actions.reduce((n, action) => n + count(action.bytes), 0)),
    deliveredBytes: sum(actions, 'deliveredBytes'),
    trimmed: actions.every(a => typeof a.trimmed === 'boolean')
      ? actions.filter(a => a.trimmed).length
      : null,
    compactions: count(turn.compactions),
    wallMs: count(turn.wallMs),
  };
}

function measureSession(session) {
  const { id, role, completed, exit, turns } = session;
  if (
    id !== '--session' ||
    !['gh', 'v19', 'v20'].includes(role) ||
    completed !== true ||
    exit !== 0 ||
    !Array.isArray(turns) ||
    !turns.length ||
    turns.some(t => typeof t.id !== 'string' || !/^[\w-]+$/.test(t.id)) ||
    new Set(turns.map(t => t.id)).size !== turns.length
  )
    throw Error('Expected a completed session with distinct question IDs');
  const rows = turns.map(measureTurn);
  const totals = {
    startupMs: count(session.startupMs),
    wallMs: count(session.wallMs),
  };
  for (const key of Object.keys(rows[0])) {
    // Session elapsed time already includes startup and inter-turn overhead.
    if (key !== 'wallMs') totals[key] = sum(rows, key);
  }
  return { totals, rows };
}

function difference(before, after) {
  return Object.fromEntries(
    Object.keys(before).map(k => [
      k,
      after[k] === null || before[k] === null ? null : after[k] - before[k],
    ])
  );
}

function nativeBuild(session) {
  const sha = session.nativeSha256;
  if (sha === undefined) return null;
  if (
    session.role !== 'v20' ||
    typeof sha !== 'string' ||
    !/^[a-f0-9]{64}$/.test(sha)
  )
    throw Error('Invalid native build identity');
  return sha;
}

export function compareSessions(baseline, candidate) {
  const left = measureSession(baseline);
  const right = measureSession(candidate);
  const digest = baseline.questionsSha256;
  if (
    typeof baseline.model !== 'string' ||
    !baseline.model ||
    baseline.model !== candidate.model ||
    baseline.agentVersion !== candidate.agentVersion ||
    digest !== candidate.questionsSha256 ||
    (digest !== undefined &&
      (typeof digest !== 'string' || !/^[a-f0-9]{64}$/.test(digest))) ||
    left.rows.length !== right.rows.length ||
    baseline.turns.some((t, i) => t.id !== candidate.turns[i].id)
  )
    throw Error('Sessions must use the same model and ordered questions');
  return {
    builds: { before: nativeBuild(baseline), after: nativeBuild(candidate) },
    questionTextVerified: digest !== undefined,
    before: left.totals,
    after: right.totals,
    delta: difference(left.totals, right.totals),
    turns: baseline.turns.map(({ id }, i) => ({
      id,
      ...difference(left.rows[i], right.rows[i]),
    })),
  };
}

if (import.meta.main) {
  const paths = process.argv.slice(2);
  if (paths.length !== 2)
    throw Error('Usage: node compare.mjs BEFORE_JSON AFTER_JSON');
  const sessions = paths.map(path => JSON.parse(readFileSync(path, 'utf8')));
  console.log(JSON.stringify(compareSessions(...sessions), null, 2));
}
