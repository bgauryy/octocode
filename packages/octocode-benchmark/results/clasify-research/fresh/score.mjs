import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';
import { fresh } from './pools.mjs';
import { evaluatePool, summary } from '../score.mjs';
import { read } from '../study.mjs';

const seen = new Set();
const earlier = new Set();
const id = ref =>
  ref.includes('/') ? ref.toLowerCase() : ref.replace(/v\d+$/, '');
for (const domain of Object.keys(fresh)) {
  for (const split of ['dev', 'test']) {
    for (const [ref, , digest] of read(`${domain}-${split}.json`).rows) {
      earlier.add(id(ref));
      earlier.add(digest);
    }
  }
}
const results = [];
const resultFile = name =>
  read(
    process.argv[2]
      ? pathToFileURL(join(process.argv[2], name))
      : `fresh/${name}`
  );
const tokens = resultFile('reader-tokens.json');
const ties = [0, 0];
const fractional = [0, 0];
const wins = [0, 0];
for (const [domain, prompts] of Object.entries(fresh)) {
  for (const split of [0, 1, 2]) {
    const name = `result-${domain}-${split}.json`;
    const { usage, joinMs, bm25Ms, coverage, rows } = resultFile(name);
    const counts = tokens[`${domain}-${split}.json`];
    assert.equal(rows.length, counts.length);
    const data = rows.map(([ref, label, digest, bm, jev], index) => {
      assert(!earlier.has(id(ref)) && !earlier.has(digest));
      earlier.add(id(ref));
      earlier.add(digest);
      if (split !== 0) {
        const indexOfLabel = Object.keys(prompts).indexOf(label);
        const hits = [bm, jev].map((scores, method) => {
          const top = Math.max(...scores);
          const tied = scores.filter(v => v === top).length;
          if (tied > 1) ties[method]++;
          if (scores[indexOfLabel] === top) fractional[method] += 1 / tied;
          return scores.indexOf(top) === indexOfLabel;
        });
        if (hits[0] !== hits[1]) wins[Number(hits[1])]++;
      }
      return [ref, label, digest, counts[index], bm, jev];
    });
    assert.equal(usage.calls, 3);
    results.push(
      evaluatePool(
        domain,
        split,
        prompts,
        data,
        { ...usage, joinMs, bm25Ms, coverage },
        seen
      )
    );
  }
}
for (const { domain, ref, digest, image } of read('fresh/visuals.json')) {
  const key = domain === 'figure' ? id(ref) : ref;
  for (const value of [key, digest, image]) {
    assert(!earlier.has(value));
    earlier.add(value);
  }
}
const test = results.filter(r => r.split !== 0);
process.stdout.write(
  `${JSON.stringify({ set: 'test sensitivity', ties, fractional, wins })}\n`
);
for (const [set, pools] of Object.entries({
  github: test.filter(r => r.domain === 'github'),
  arxiv: test.filter(r => r.domain === 'arxiv'),
  test,
  all: results,
}))
  process.stdout.write(`${JSON.stringify({ set, ...summary(pools) })}\n`);
