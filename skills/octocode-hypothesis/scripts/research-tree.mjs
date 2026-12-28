#!/usr/bin/env node
/**
 * Checks a research tree (SKILL.md steps 4 and 7): one plan row per claim, grouped by sub-question and worker.
 * Joins source/POC evidence and names unresolved verdicts, protocol gaps and the next kind of check.
 * Reads files; changes nothing and executes no POC commands.
 */
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { errorMessage, fail } from './lib/fail.mjs';
import { isMainModule } from './lib/entrypoint.mjs';
import { KINDS, queryRoutes } from './lib/search-routes.mjs';
import { CLAIM_STATUSES } from './lib/claim-status.mjs';
import { CLAIM_KINDS, validateProtocol, validateRevision } from './lib/research-protocol.mjs';

export const SURFACES = [...KINDS, 'github'];
export const DIRECTIONS = ['supports', 'refutes'];
// Ledger statuses that count as evidence (references/source-verification.md).
const COUNTED = new Set(['verified', 'verified-manual']);

const USAGE = `Usage: research-tree.mjs --plan <plan.jsonl> [--routes] [--verified <ledger.verified.jsonl>]... [--previous-plan <snapshot.jsonl>]

Checks the research plan: one JSON line per claim, a leaf of decision → sub-question → claim → queries.
  {"id":"C1","kind":"fact|hypothesis","question":"<sub-question>","claim":"<one falsifiable sentence>","rival":"<strongest rival>",
   "refutedBy":"<observation that would refute it>","option":"<option id, optional>","worker":"<worker, optional>",
   "queries":[{"direction":"supports|refutes","surface":"web|news|papers|github","text":"<query>"}]}
Every claim needs a kind, rival and refuting observation. Facts and source-based hypotheses need a query in each
direction. Hypotheses need protocol; a local POC may use queries:[] instead of inventing a web search.
protocol: {version:1, method:"source|poc", test:"<source check or exact run command>",
  predictions:{hypothesis:"<predicted observation>", rival:"<different observation>"}, assumptions:["<assumption>"],
  controls:{positive:{check:"<check>"}, negative:{check:"<check>"}, fidelity:{check:"<check>"}},
  measures:"<variables, units, threshold and rationale>", analysis:"<sampling/uncertainty plan>",
  stoppingRule:"<predeclared stop>", outcomes:{supports:"<rule>", refutes:"<rule>", inconclusive:"<rule>", invalid:"<rule>"}}
Each control may instead be {notApplicable:"<reason>"}. Different prediction/outcome text is required;
scientific adequacy still needs review. Preserve the pre-run plan snapshot. Revisions require --previous-plan,
the next version and protocol.amendment. The digest binds claim scope and protocol; key order does not matter.
After a POC, pass the matching pre-run --previous-plan and add result:{protocolDigest:"<digest printed at planning>", status:"valid|invalid|inconclusive",
  claimStatus:"supported|contradicted|unresolved", observed:"<actual result>", evidence:"<existing raw-results file>",
  controls:{positive:"pass|fail|notApplicable", negative:"pass|fail|notApplicable", fidelity:"pass|fail|notApplicable"}}.
Evidence paths resolve from the plan file. Failed controls require invalid; invalid/inconclusive stays unresolved.
No result means unrun. A result with a changed protocol digest is refused. Commands are never executed here.

Prints JSON on stdout:
  questions[]        each sub-question with its claim ids, in plan order
  workers[]          each worker (or "unassigned") with its claim ids and surfaces: one brief per worker
  routes[]           only with --routes: worker, surface, distinct queries with uses (id, direction).
                     For papers, web and news, searchArgs is a literal argv array for search.mjs.
                     Inspect before sending. GitHub uses Octocode separately. This preview makes no requests.
  claims             planned claims
  protocols[]        hypothesis id, version, digest, method, test and execution status
Always, joining any --verified files (verify-claims.mjs --out) whose "decides" is a claim id:
  coverage[]         per claim: verified rows, supports, refutes, distinct sources, claimStatus values, unverified
                     rows, sourceCoverage: none, supportOnly, refuteOnly or bothSides, and reasons/action
  sourceCoverageCounts claims per source-coverage category, independent of the POC verdict
  deepen[]           unsettled claims with reasons and action: research, assessEvidence, runPOC, repairPOC or refinePOC
                     Both sides is coverage only. A consistent supported/contradicted verdict may settle one side;
                     missing/invalid/conflicting/unresolved verdicts or unverified evidence keep the claim open.
  conflicting[]      claims whose rows carry different claimStatus values
  unplanned[]        decides ids in the ledgers that the plan does not name
Exit 0 with a result, 1 when the plan holds no claim, 2 for invalid input (the message names file:line).`;

class InvalidPlan extends Error {}

/** Parses JSONL files into objects with their file:line; a malformed line is invalid input. */
export function readJsonl(path, read = (p) => readFileSync(p, 'utf8')) {
  let text;
  try { text = read(path); } catch (error) { throw new InvalidPlan(`cannot read ${path}: ${errorMessage(error)}`); }
  const rows = [];
  text.split('\n').forEach((line, index) => {
    if (!line.trim()) return;
    let row;
    try { row = JSON.parse(line); } catch { throw new InvalidPlan(`${path}:${index + 1}: not a JSON object`); }
    if (!row || typeof row !== 'object' || Array.isArray(row)) throw new InvalidPlan(`${path}:${index + 1}: not a JSON object`);
    rows.push({ ...row, at: `${path}:${index + 1}`, baseDir: dirname(resolve(path)) });
  });
  return rows;
}

const text = (v) => typeof v === 'string' && v.trim().length > 0;

function validatePlan(rows, previous) {
  const ids = new Map();
  const protocols = [];
  const before = new Map((previous ?? []).map((row) => [row.id, row]));
  for (const row of rows) {
    for (const field of ['id', 'question', 'claim', 'rival', 'refutedBy']) {
      if (!text(row[field])) throw new InvalidPlan(`${row.at}: "${field}" must be a non-empty string`);
    }
    for (const field of ['option', 'worker']) {
      if (row[field] != null && !text(row[field])) throw new InvalidPlan(`${row.at}: "${field}" must be a non-empty string when set`);
    }
    if (!CLAIM_KINDS.includes(row.kind)) throw new InvalidPlan(`${row.at}: "kind" must be one of ${CLAIM_KINDS.join(', ')}`);
    if (ids.has(row.id)) throw new InvalidPlan(`${row.at}: id ${row.id} repeats ${ids.get(row.id)}`);
    ids.set(row.id, row.at);
    if (row.kind === 'hypothesis') {
      try {
        protocols.push(validateProtocol(row));
        validateRevision(row, before.get(row.id));
      } catch (error) { throw new InvalidPlan(errorMessage(error)); }
    } else if (row.protocol != null || row.result != null || before.get(row.id)?.kind === 'hypothesis') {
      throw new InvalidPlan(`${row.at}: a protocol/result belongs to a hypothesis; changing its kind requires a new claim id`);
    }
    if (!Array.isArray(row.queries)) throw new InvalidPlan(`${row.at}: "queries" must be an array`);
    row.queries.forEach((q, i) => {
      if (!q || !DIRECTIONS.includes(q.direction)) throw new InvalidPlan(`${row.at}: queries[${i}].direction must be one of ${DIRECTIONS.join(', ')}`);
      if (!SURFACES.includes(q.surface)) throw new InvalidPlan(`${row.at}: queries[${i}].surface must be one of ${SURFACES.join(', ')}`);
      if (!text(q.text)) throw new InvalidPlan(`${row.at}: queries[${i}].text must be a non-empty string`);
    });
    for (const direction of row.protocol?.method === 'poc' ? [] : DIRECTIONS) {
      if (!row.queries.some((q) => q.direction === direction)) throw new InvalidPlan(`${row.at}: claim ${row.id} has no "${direction}" query; plan both directions`);
    }
  }
  return protocols;
}

/** Groups a validated plan into sub-questions and worker assignments. */
export function planTree(plan, previous) {
  const protocols = validatePlan(plan, previous);
  const questions = new Map();
  const workers = new Map();
  for (const row of plan) {
    const q = questions.get(row.question) || { question: row.question, claims: [] };
    q.claims.push(row.id);
    questions.set(row.question, q);
    const name = row.worker || 'unassigned';
    const w = workers.get(name) || { worker: name, claims: [], surfaces: [] };
    w.claims.push(row.id);
    for (const { surface } of row.queries) if (!w.surfaces.includes(surface)) w.surfaces.push(surface);
    workers.set(name, w);
  }
  return { claims: plan.length, questions: [...questions.values()], workers: [...workers.values()], protocols };
}

const sourceCoverageOf = (supports, refutes) => (supports && refutes ? 'bothSides' : supports ? 'supportOnly' : refutes ? 'refuteOnly' : 'none');

/** Joins verified ledger rows to the planned claims by their `decides` id. */
export function coverage(plan, ledgerRows) {
  const planned = new Set(plan.map((row) => row.id));
  const byClaim = new Map(plan.map((row) => [row.id, []]));
  const unplanned = new Map();
  for (const row of ledgerRows) {
    if (!text(row.decides)) continue;
    if (planned.has(row.decides)) byClaim.get(row.decides).push(row);
    else unplanned.set(row.decides, (unplanned.get(row.decides) || 0) + 1);
  }
  const rows = plan.map((claim) => {
    const { id } = claim;
    const all = byClaim.get(id);
    const counted = all.filter((r) => COUNTED.has(r.verification?.status));
    const supports = counted.filter((r) => r.direction === 'supports').length;
    const refutes = counted.filter((r) => r.direction === 'refutes').length;
    const poc = claim.protocol?.method === 'poc';
    const statuses = [...new Set([...counted.map((r) => r.claimStatus), ...(poc && claim.result ? [claim.result.claimStatus] : [])].filter(Boolean))];
    const sources = new Set(counted.map((r) => r.verification?.finalUrl || r.url)).size;
    const reasons = [];
    if (!poc && !counted.length) reasons.push('noVerifiedEvidence');
    if (poc && !claim.result) reasons.push('unrunPOC');
    if (poc && claim.result?.status === 'invalid') reasons.push('invalidPOC');
    if (poc && claim.result?.status === 'inconclusive') reasons.push('inconclusivePOC');
    if (!statuses.length || (!poc && counted.some((r) => !r.claimStatus))) reasons.push('missingVerdict');
    if (statuses.some((status) => !CLAIM_STATUSES.has(status))) reasons.push('invalidVerdict');
    if (statuses.includes('unresolved')) reasons.push('unresolvedVerdict');
    if (statuses.length > 1) reasons.push('conflictingVerdicts');
    if (all.length > counted.length) reasons.push('unverifiedEvidence');
    const action = !reasons.length ? null : all.length > counted.length ? 'assessEvidence' : poc ? !claim.result ? 'runPOC' : claim.result.status === 'invalid' ? 'repairPOC' : 'refinePOC' : counted.length ? 'assessEvidence' : 'research';
    return { id, verified: counted.length, supports, refutes, sources, claimStatus: statuses, unverified: all.length - counted.length, sourceCoverage: sourceCoverageOf(supports, refutes), reasons, action };
  });
  const sourceCoverageCounts = Object.fromEntries(['none', 'supportOnly', 'refuteOnly', 'bothSides'].map((s) => [s, rows.filter((r) => r.sourceCoverage === s).length]));
  return {
    coverage: rows,
    sourceCoverageCounts,
    deepen: rows.filter((r) => r.reasons.length).map(({ id, sourceCoverage, reasons, action }) => ({ id, sourceCoverage, reasons, action })),
    conflicting: rows.filter((r) => r.claimStatus.length > 1).map((r) => ({ id: r.id, claimStatus: r.claimStatus })),
    unplanned: [...unplanned].map(([decides, count]) => ({ decides, rows: count })),
  };
}

function parseArgs(argv) {
  const opts = { plan: null, verified: [], previous: null, routes: false };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === '--help' || flag === '-h') { console.log(USAGE); process.exit(0); }
    if (flag === '--routes') { opts.routes = true; continue; }
    if (!['--plan', '--verified', '--previous-plan'].includes(flag)) fail('invalidArguments', `Unknown option: ${flag} (see --help)`, 2);
    const value = argv[i + 1];
    if (value == null || value.startsWith('--')) fail('invalidArguments', `missing value for ${flag}`, 2);
    i += 1;
    if (flag === '--plan') {
      if (opts.plan) fail('invalidArguments', 'give one --plan file', 2);
      opts.plan = value;
    } else if (flag === '--previous-plan') {
      if (opts.previous) fail('invalidArguments', 'give one --previous-plan file', 2);
      opts.previous = value;
    } else opts.verified.push(value);
  }
  if (!opts.plan) fail('invalidArguments', '--plan is required (see --help)', 2);
  return opts;
}

if (isMainModule(import.meta.url)) {
  const opts = parseArgs(process.argv.slice(2));
  let result;
  try {
    const plan = readJsonl(opts.plan);
    if (!plan.length) fail('noClaims', `no claim rows in ${opts.plan}`, 1);
    const previous = opts.previous ? readJsonl(opts.previous) : undefined;
    if (previous) {
      // A saved snapshot can already be a revision; validate its shape without demanding its entire history.
      const ids = new Set();
      for (const row of previous) {
        if (!text(row.id) || ids.has(row.id)) throw new InvalidPlan(`${row.at}: missing or repeated previous claim id`);
        ids.add(row.id);
        if (row.kind === 'hypothesis') {
          try { validateProtocol(row); } catch (error) { throw new InvalidPlan(errorMessage(error)); }
        }
      }
    }
    result = { ...planTree(plan, previous), ...coverage(plan, opts.verified.flatMap((path) => readJsonl(path))) };
    if (opts.routes) result.routes = queryRoutes(plan);
  } catch (error) {
    if (error instanceof InvalidPlan) fail('invalidPlan', error.message, 2);
    throw error;
  }
  console.log(JSON.stringify({ ok: true, ...result }, null, 2));
}
