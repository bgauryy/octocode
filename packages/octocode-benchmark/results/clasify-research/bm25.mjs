// stdin is a preview query. Only the descriptions and question text are used.
import { readFileSync } from 'node:fs';

const stop = new Set(
  'a an and as at by for from in into is of on or the to with'.split(' ')
);
const terms = text =>
  (text.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [])
    .filter(w => !stop.has(w))
    .map(w => (w.length > 3 && !w.endsWith('ss') ? w.replace(/s$/, '') : w));
const { content, questions } = JSON.parse(readFileSync(0, 'utf8')).queries[0];
const docs = content.map(terms);
const avg = docs.reduce((sum, d) => sum + d.length, 0) / docs.length;
const df = new Map();
for (const tokens of docs)
  for (const t of new Set(tokens)) df.set(t, (df.get(t) ?? 0) + 1);
const topics = Object.values(questions).map(
  q => new Set(terms(q.instructions))
);
const k = 1.2,
  b = 0.75;
process.stdout.write(
  JSON.stringify(
    docs.map(doc => {
      const counts = new Map();
      for (const t of doc) counts.set(t, (counts.get(t) ?? 0) + 1);
      const norm = k * (1 - b + (b * doc.length) / avg);
      return topics.map(query => {
        let sum = 0;
        for (const t of query) {
          const tf = counts.get(t);
          if (!tf) continue;
          const idf = Math.log(
            1 + (docs.length - df.get(t) + 0.5) / (df.get(t) + 0.5)
          );
          sum += (idf * tf * (1 + k)) / (tf + norm);
        }
        return sum;
      });
    })
  )
);
