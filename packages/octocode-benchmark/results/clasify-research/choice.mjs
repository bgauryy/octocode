// Exploratory closed-set comparison. Reconstruct the same two question
// shapes and replay the stored scores through the shared routing code.
import { read, replay, topics } from './study.mjs';
import { format } from 'node:util';
import assert from 'node:assert/strict';

const fit = {
  github:
    'Configuration, databases, distributed systems, logging, messaging or tests.',
  arxiv:
    'Information retrieval, language, computer vision, robotics, databases or software engineering.',
};

for (const split of ['dev', 'test']) {
  const total = {
    inputTokens: 0,
    outputTokens: 0,
    calls: 0,
    previewMs: 0,
    liveMs: 0,
    correct: 0,
    reviewed: 0,
    routedCorrect: 0,
  };
  for (const domain of Object.keys(topics)) {
    const file = `${domain}-${split}.json`;
    const base = read(file).rows;
    const { rows, run } = read(`choice-${file}`);
    assert.equal(rows.length, base.length);
    const labels = Object.keys(topics[domain]);
    const keyed = values =>
      Object.fromEntries(values.map((v, j) => [`q${j}`, v]));
    const questions = {
      topic: {
        type: 'choice',
        instructions:
          'Which topic best describes the primary contribution of this item?',
        criteria: keyed(Object.values(topics[domain])),
      },
      fits: {
        type: 'noul',
        instructions:
          'Does at least one of the proposed topics describe this item?',
        criteria: {
          true: fit[domain],
          false: 'The main purpose is outside all of the listed topics.',
        },
      },
    };
    const units = Object.fromEntries(
      rows.map(([idx, noul, probabilities], i) => {
        assert.equal(probabilities.length, labels.length);
        assert(probabilities.every(x => x >= 0 && x <= 1));
        return [
          i,
          {
            topic: { choice: `q${idx}`, probabilities: keyed(probabilities) },
            fits: { noul },
          },
        ];
      })
    );
    const result = replay(base, questions, units);
    assert.equal(result.routes.length + result.review.length, rows.length);
    const correct = rows.filter(
      ([idx], i) => labels[idx] === base[i][1]
    ).length;
    const routedCorrect = result.routes.filter(
      ({ unit, choice }) => labels[Number(choice.slice(1))] === base[unit][1]
    ).length;
    process.stdout.write(
      `${format(domain, split, { correct, routedCorrect, reviewed: result.review.length })}\n`
    );
    for (const [k, v] of Object.entries(run)) total[k] += v;
    total.correct += correct;
    total.reviewed += result.review.length;
    total.routedCorrect += routedCorrect;
  }
  process.stdout.write(`${format(split, total)}\n`);
}
