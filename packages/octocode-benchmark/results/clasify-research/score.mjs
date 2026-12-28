// Replay with Node. Rows hold ref, label, excerpt digest, reader tokens,
// then BM25 and Jev vectors in topics.json order. No API calls or keys.
import { format } from 'node:util';
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import assert from 'node:assert/strict';
import { read, replay, topics, usd, YES } from './study.mjs';
const methods = ['bm25', 'clasify', 'fusion'];
const sum = xs => xs.reduce((s, x) => s + x, 0);
const average = xs => sum(xs) / xs.length;
const round = x => Number(x.toFixed(5));
const order = xs => [...xs.keys()].sort((i, j) => xs[j] - xs[i] || i - j);

const repeatDir = process.argv
  .find(arg => arg.startsWith('--repeat='))
  ?.slice('--repeat='.length);

function evaluate(domain, split, seen) {
  const file = `${domain}-${split}.json`;
  const saved = read(file);
  const { rows } = saved;
  const run =
    repeatDir || process.argv.includes('--repeat')
      ? applyRepeat(
          rows,
          read(
            repeatDir
              ? pathToFileURL(resolve(repeatDir, file))
              : `repeat/${file}`
          )
        )
      : saved.run;
  return evaluatePool(domain, split, topics[domain], rows, run, seen);
}

export function evaluatePool(domain, split, prompts, rows, run, seen) {
  const labels = Object.keys(prompts);
  assert.equal(rows.length, 120);
  assert.equal(run.coverage.answered, rows.length);
  for (const [ref, label, digest, tokens, bm, jev] of rows) {
    assert(!seen.has(ref) && !seen.has(digest));
    seen.add(ref);
    seen.add(digest);
    assert(labels.includes(label) && tokens > 0);
    for (const scores of [bm, jev]) {
      assert.equal(scores.length, labels.length);
      assert(scores.every(Number.isFinite));
    }
    assert(jev.every(v => v >= 0 && v <= 1));
  }
  const correct = [4, 5].map(
    col => rows.filter(row => labels[order(row[col])[0]] === row[1]).length
  );
  const questions = Object.fromEntries(
    labels.map(label => [label, { instructions: prompts[label] }])
  );
  const units = Object.fromEntries(
    rows.map((row, i) => [
      i,
      Object.fromEntries(
        labels.map((label, q) => [label, { noul: row[5][q] }])
      ),
    ])
  );
  let queue = replay(rows, questions, units);
  const { rankings } = queue;
  const checked = new Set();
  // Simulate verifying all questions on the first visit to each excerpt.
  while (queue.nextReads.length) {
    for (const { unit, questions: matches } of queue.nextReads) {
      const [ref] = queue.sources[unit];
      assert.equal(ref, rows[unit][0]);
      assert.deepEqual(
        matches,
        labels.filter((_, q) => rows[unit][5][q] >= YES)
      );
      assert(!checked.has(ref));
      checked.add(ref);
    }
    queue = replay(rows, questions, units, [...checked]);
    assert.deepEqual(queue.rankings, rankings);
  }
  const expected = rows
    .filter(row => row[5].some(p => p >= YES))
    .map(row => row[0]);
  assert.deepEqual(checked, new Set(expected));
  if (process.argv.includes('--leads'))
    process.stdout.write(
      `${domain} ${split} distinct leads ${checked.size}/${rows.length}\n`
    );
  const queries = labels.map((label, q) => {
    const base = order(rows.map(row => row[4][q]));
    const model = rankings[label].map(r => r.unit);
    assert.deepEqual(model, order(rows.map(row => row[5][q])));
    const fused = Array(rows.length).fill(0);
    for (const list of [base, model])
      list.forEach((i, r) => {
        fused[i] += 1 / (60 + r + 1);
      });
    const results = [base, model, order(fused)].map(ranking => {
      const hits = [];
      let tokens = 0;
      ranking.forEach((i, rank) => {
        if (hits.length < 10) tokens += rows[i][3];
        if (rows[i][1] === label) hits.push(rank + 1);
      });
      assert.equal(hits.length, 20);
      return {
        ap: average(hits.map((r, i) => (i + 1) / r)),
        p10: hits.filter(r => r <= 10).length / 10,
        r20: hits.filter(r => r <= 20).length / hits.length,
        reads: hits[9],
        tokens,
      };
    });
    return { label, results };
  });
  return { domain, split, queries, run, correct };
}

export function summary(pools) {
  const queries = pools.flatMap(p => p.queries);
  const totals = methods.map((method, m) => {
    const column = key => queries.map(q => q.results[m][key]);
    return {
      method,
      correct: m < 2 ? sum(pools.map(p => p.correct[m])) : null,
      map: round(average(column('ap'))),
      p10: round(average(column('p10'))),
      r20: round(average(column('r20'))),
      reads: sum(column('reads')),
      readerTokens: sum(column('tokens')),
    };
  });
  const usage = Object.fromEntries(
    [
      'bm25Ms',
      'previewMs',
      'liveMs',
      'joinMs',
      'calls',
      'inputTokens',
      'outputTokens',
    ].map(k => [k, round(sum(pools.map(p => p.run[k])))])
  );
  usage.usd = usd(usage.inputTokens);
  return {
    totals,
    usage,
    apWins: queries.filter(q => q.results[1].ap > q.results[0].ap).length,
  };
}

function applyRepeat(rows, { run, changes }) {
  let previous = -1;
  for (const [index, vector] of changes) {
    assert(Number.isInteger(index) && index > previous && index < rows.length);
    assert.notDeepEqual(vector, rows[index][5]);
    rows[index][5] = vector;
    previous = index;
  }
  return run;
}

if (import.meta.main) {
  const seen = new Set();
  const pools = [];
  for (const split of process.argv.includes('--dev')
    ? ['dev']
    : ['dev', 'test']) {
    const set = Object.keys(topics).map(domain =>
      evaluate(domain, split, seen)
    );
    for (const p of set) {
      if (process.argv.includes('--topics'))
        for (const q of p.queries)
          process.stdout.write(
            `${format(
              p.split,
              p.domain,
              q.label,
              q.results.map(r => [round(r.ap), r.reads])
            )}\n`
          );
      process.stdout.write(
        `${format(p.domain, split, JSON.stringify(summary([p]).totals))}\n`
      );
    }
    process.stdout.write(`${format(split, JSON.stringify(summary(set)))}\n`);
    pools.push(...set);
  }
  if (pools.length === 4)
    process.stdout.write(
      `${format('overall', JSON.stringify(summary(pools)))}\n`
    );
}
