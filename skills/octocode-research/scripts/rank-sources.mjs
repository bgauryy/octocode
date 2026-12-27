#!/usr/bin/env node
// Offline adapter for Octocode clasify. Source references stay local.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { isMainModule } from './lib/entrypoint.mjs';
import { fail } from './lib/fail.mjs';

const help = `node scripts/rank-sources.mjs [--rank reply.json [--checked checked.json]] < sources.json
Start offline: node scripts/rank-sources.mjs --example > sources.json
Read short lists directly. For many excerpts ask separate questions for support and counterexamples.
Optional model, maxRequests (default 1), and criteria per question. A noul can use criteria alone.
For one primary label, supply one choice with named criteria and one noul testing whether any label fits.
Default: emit a clasify preview. Inspect scope, cost and permission before a live call.
Keep the generated question keys unchanged. --rank checks them against the original inventory and plan.
Use the complete --json --all-pages reply. The helper makes no network calls.
For independent questions open sources[unit] for nextReads. Verify the original and check unscored separately.
--checked accepts a JSON array of already inspected refs. It only advances suggestions for independent questions.`;
export const YES = 0.7;
const example = {
  sources: [
    { ref: 'paper A, results', text: 'On the same queries, reranking raised recall at 10 from 0.51 to 0.64.' },
    { ref: 'repository B, test', text: 'The relevant file was absent from the shortlist and could never be promoted.' },
    { ref: 'paper C, methods', text: 'We compare keyword ranking and semantic reranking.' },
  ],
  questions: {
    gain: { instructions: 'Reports a measured retrieval improvement over a baseline.' },
    miss: { instructions: 'Shows a relevant source lost before reranking.' },
  },
};
const nonblank = value => typeof value === 'string' && value.trim().length > 0;
const record = value => value && typeof value === 'object' && !Array.isArray(value);

function question([key, q]) {
  if (!nonblank(key) || !record(q)) throw Error(help);
  const { type = 'noul', instructions, criteria } = q;
  if (type === 'noul') {
    if (!nonblank(instructions) && !nonblank(criteria?.true) && !nonblank(criteria?.false)) throw Error(help);
  } else if (type !== 'choice' || !nonblank(instructions) || !record(criteria) || !Object.keys(criteria).length) {
    throw Error(help);
  }
  return [key, { type, ...(instructions !== undefined && { instructions }), ...(criteria !== undefined && { criteria }) }];
}

function prepare({ sources, questions, model, maxRequests = 1 }) {
  if (!Array.isArray(sources) || !sources.length || !record(questions) || !Object.keys(questions).length ||
      !Number.isSafeInteger(maxRequests) || maxRequests < 1 || (model !== undefined && !nonblank(model))) throw Error(help);
  const byText = new Map();
  const byRef = new Map();
  for (const item of sources) {
    if (!nonblank(item?.ref) || !nonblank(item.text)) throw Error(help);
    const { ref, text } = item;
    if (byRef.has(ref)) {
      if (byText.get(text)?.unit !== byRef.get(ref)) throw Error('Conflicting text for a reference. Use distinct revision and span references.');
      continue;
    }
    if (!byText.has(text)) byText.set(text, { unit: byText.size, refs: [] });
    const group = byText.get(text);
    byRef.set(ref, group.unit);
    group.refs.push(ref);
  }
  const asks = Object.entries(questions).map(question);
  const choices = asks.filter(([, q]) => q.type === 'choice');
  if (choices.length && (choices.length !== 1 || asks.length !== 2)) throw Error(help);
  const refs = Array.from(byText.values(), group => group.refs);
  const query = {
    operation: 'evaluate', preview: true, maxRequests, view: 'details', each: true,
    content: [...byText.keys()], ...(model && { model }),
  };
  // Unit indices alone cannot identify a batch. Octocode echoes question keys
  // even on partial answers. Bind every key to the same ordered, deduplicated
  // plan. This detects mix-ups, not deliberate changes to an approved request.
  const batch = createHash('sha256').update(JSON.stringify([query, refs, asks])).digest('hex').slice(0, 32);
  const names = new Map();
  query.questions = Object.fromEntries(asks.map(([name, ask], index) => {
    const key = `q${index}_${batch}`;
    names.set(key, name);
    return [key, ask];
  }));
  return { query, refs, byRef, names, choice: choices[0] };
}

export function planSources(input) {
  return { queries: [prepare(input).query] };
}

function probability(cell) {
  const p = cell?.noul;
  if (p !== undefined && (!Number.isFinite(p) || p < 0 || p > 1)) throw Error('Expected a probability between 0 and 1.');
  return p;
}

function readBatch(reply, { refs, names }) {
  const row = reply?.results?.[0];
  const data = row?.data;
  if (!Array.isArray(reply?.results) || reply.results.length !== 1 || row?.index !== 0 || data?.preview ||
      [reply, row, data].some(part => part?.error || part?.status === 'error' || part?.next?.input || part?.responsePagination?.next) ||
      !record(data?.units) || data.coverage?.totalUnits !== refs.length) {
    throw Error('Expected a single matching clasify details result. Check errors, coverage and remaining pages.');
  }
  const units = refs.map(() => Object.create(null));
  let matched = false;
  for (const [id, cells] of Object.entries(data.units)) {
    if (!/^(0|[1-9]\d*)$/.test(id) || Number(id) >= refs.length || !record(cells)) throw Error('Unexpected source unit.');
    for (const [key, cell] of Object.entries(cells)) {
      if (!names.has(key)) throw Error('Wrong batch or question key. Use the original inventory and its matching reply.');
      matched = true;
      if (cell?.status !== 'error' && cell?.status !== 'unassessed') units[id][names.get(key)] = cell;
    }
  }
  if (!matched) throw Error('No question key to identify this batch. Inspect the saved reply for errors.');
  const warnings = [...new Set([reply, row, data].flatMap(part => part.warnings ?? []))];
  return { units, data, warnings };
}

export function rankSources(input, reply, checkedRefs = []) {
  const plan = prepare(input);
  const { query, refs, byRef, names, choice: exclusive } = plan;
  const { units, data, warnings } = readBatch(reply, plan);
  const keys = [...names.values()];
  const common = { sources: refs, coverage: data.coverage, model: data.model, modelRequested: query.model, usage: data.usage,
    warnings };
  if (!Array.isArray(checkedRefs) || (exclusive && checkedRefs.length)) throw Error(help);
  if (exclusive) {
    const [choiceKey, { criteria }] = exclusive;
    const fitKey = keys.find(key => key !== choiceKey);
    const routes = [], review = [];
    for (const unit of refs.keys()) {
      const choice = units[unit][choiceKey]?.choice;
      const fit = probability(units[unit][fitKey]);
      if (choice !== undefined && (typeof choice !== 'string' || !Object.hasOwn(criteria, choice))) {
        throw Error('Unexpected choice in reply.');
      }
      if (choice !== undefined && fit >= YES) routes.push({ unit, choice, fit });
      else review.push(unit);
    }
    return { ...common, routes, review };
  }
  // The wire keys are original array indices. Object order and the best
  // answer across all questions are both wrong for individual queues.
  const rankings = Object.create(null);
  const unscored = Object.create(null);
  const checked = new Set(checkedRefs.map(ref => {
    if (!byRef.has(ref)) throw Error('Unknown checked reference. Use refs from the same source inventory.');
    return byRef.get(ref);
  }));
  const leads = new Set();
  for (const key of keys) {
    const ranked = [];
    const missing = [];
    for (const unit of refs.keys()) {
      const noul = probability(units[unit][key]);
      if (noul === undefined) missing.push(unit);
      else ranked.push({ unit, noul });
    }
    rankings[key] = ranked.sort((a, b) => b.noul - a.noul || a.unit - b.unit);
    unscored[key] = missing;
    const lead = ranked.find(r => r.noul >= YES && !checked.has(r.unit));
    if (lead) leads.add(lead.unit);
  }
  // Checked refs advance every queue. Surface secondary matches on this visit.
  const nextReads = Array.from(leads, unit => ({
    unit, questions: keys.filter(key => units[unit][key]?.noul >= YES),
  }));
  return { ...common, nextReads, rankings, unscored };
}

if (isMainModule(import.meta.url)) {
  const args = process.argv.slice(2);
  if (args.length === 1 && args[0] === '--help') console.log(help);
  else if (args.length === 1 && args[0] === '--example') console.log(JSON.stringify(example, null, 2));
  else {
    if (args.length && !(args[0] === '--rank' && (args.length === 2 ||
        (args.length === 4 && args[2] === '--checked')))) fail('invalidInput', help, 2);
    try {
      const read = path => JSON.parse(readFileSync(path, 'utf8'));
      const input = read(0);
      const output = args.length ? rankSources(input, read(args[1]), args.length === 4 ? read(args[3]) : []) : planSources(input);
      console.log(JSON.stringify(output));
    } catch (error) {
      fail('invalidInput', error instanceof SyntaxError ? 'Expected JSON input and reply.' : error.message, 2);
    }
  }
}
