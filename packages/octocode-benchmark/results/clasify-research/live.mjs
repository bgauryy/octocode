// Live runner shared by the full retrieval rerun and the paired agent study.
// Only the explicitly selected benchmark can contact the provider.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { model, topics } from './study.mjs';
import {
  planSources,
  rankSources,
} from '../../../../skills/common/scripts/rank-sources.mjs';

const read = path => JSON.parse(readFileSync(path));
const here = import.meta.dirname;
const digest = text => createHash('sha256').update(text).digest('hex');
const scratch = process.argv[3];
export const active = process.argv[2];
export const modes = [
  '--live-pools',
  '--live-agent',
  '--live-boxes',
  '--live-followup',
];
const root = resolve(here, '../../../..');

export function load(domain, split) {
  const file = `${domain}-${split}.json`;
  const records = read(join(scratch, file));
  const { rows } = read(join(here, file));
  assert.deepEqual(
    records.map(({ ref, label, text }) => [ref, label, digest(text)]),
    rows.map(r => r.slice(0, 3))
  );
  return { records, rows };
}

function run(script, args, input) {
  const start = performance.now();
  let output;
  try {
    output = execFileSync(process.execPath, [script, ...args], {
      input: JSON.stringify(input),
      cwd: root,
    });
  } catch (error) {
    // Node's Buffer diagnostic hides the actual CLI error on nonzero exits.
    if (error.stdout?.length) process.stderr.write(error.stdout);
    throw error;
  }
  return { reply: JSON.parse(output), ms: performance.now() - start };
}

export function tool(name, input) {
  const result = run(
    'packages/octocode-mcp/dist/index.js',
    [name, '--input', '-', '--json', '--all-pages'],
    input
  );
  const { results, next, responsePagination } = result.reply;
  assert.equal(results.length, 1);
  assert(
    !next?.input &&
      !responsePagination?.next &&
      !results[0].data?.error &&
      results[0].status !== 'error'
  );
  return { ...result, data: results[0].data };
}

export function classify(plan) {
  const [query] = plan.queries;
  const { preview, operation, maxRequests, view, ...selection } = query;
  assert(
    preview &&
      operation === 'evaluate' &&
      view === 'details' &&
      selection.model === model
  );
  const check = tool('clasify', plan);
  const p = check.data.preview;
  assert.deepEqual(
    p.destinations.map(d => d.origin),
    ['https://api.typesafe.ai']
  );
  assert.deepEqual(p.selection, selection);
  assert((p.requestsPlanned ?? 1) <= maxRequests);
  if (!modes.includes(active) && active !== '--live-fresh')
    throw Error('Live benchmark flag required');
  const live = tool('clasify', { queries: [{ ...query, preview: false }] });
  const { calls, inputTokens, outputTokens } = live.data.usage;
  assert(
    !live.data.replayed &&
      calls > 0 &&
      calls <= maxRequests &&
      inputTokens > 0 &&
      outputTokens > 0
  );
  return {
    ...live,
    run: {
      calls,
      inputTokens,
      outputTokens,
      previewMs: check.ms,
      liveMs: live.ms,
    },
  };
}

function texts(records, prompts, maxRequests = 1) {
  const questions = Object.fromEntries(
    prompts.map((instructions, i) => [`q${i}`, { instructions }])
  );
  return { sources: records, questions, model, maxRequests };
}

// Both live studies consume the validated local queues. Raw response keys
// belong to the preview and are never inferred from a topic name.
export function classifyTexts(
  records,
  prompts,
  { pool = false, baseline } = {}
) {
  const input = texts(records, prompts, pool ? 3 : 1);
  const plan = planSources(input);
  let bm;
  if (pool) {
    bm = run(join(here, 'bm25.mjs'), [], plan);
    if (baseline) assert.deepEqual(bm.reply, baseline);
  }
  const { reply, run: usage } = classify(plan);
  const start = performance.now();
  const { coverage, rankings, nextReads } = rankSources(input, reply);
  assert.equal(coverage.answered, records.length);
  const scores = records.map(() => []);
  for (const key of Object.keys(input.questions)) {
    assert.equal(rankings[key].length, records.length);
    for (const { unit, noul } of rankings[key]) scores[unit].push(noul);
  }
  return {
    scores,
    nextReads,
    bm: bm?.reply,
    usage,
    coverage,
    joinMs: performance.now() - start,
    bm25Ms: bm?.ms,
    pages: reply.pages,
  };
}

export function repeat(dir) {
  for (const split of ['dev', 'test'])
    for (const domain of Object.keys(topics)) {
      const { records, rows } = load(domain, split);
      const { scores, usage, bm25Ms, coverage, joinMs, pages } = classifyTexts(
        records,
        Object.values(topics[domain]),
        { pool: true, baseline: rows.map(r => r[4]) }
      );
      const runInfo = {
        ...usage,
        bm25Ms,
        coverage,
        joinMs,
        pages,
        modelRequested: model,
      };
      const changes = scores.flatMap((v, i) =>
        JSON.stringify(v) === JSON.stringify(rows[i][5]) ? [] : [[i, v]]
      );
      const file = `${domain}-${split}`;
      writeFileSync(
        join(dir, `${file}.json`),
        JSON.stringify({ run: runInfo, changes })
      );
      process.stdout.write(
        `${JSON.stringify({ file, ...runInfo, changed: changes.length })}\n`
      );
    }
}
