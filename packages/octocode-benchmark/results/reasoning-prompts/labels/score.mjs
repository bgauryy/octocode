import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const read = file => readFileSync(new URL(file, import.meta.url), 'utf8');
const grades = JSON.parse(read('grades.json'));
const results = JSON.parse(read('results.json'));
const prompts = JSON.parse(read('prefixes.json'));
assert.equal(
  prompts.named.replace(/(?:Socrates|Aristotle|Archimedes) \([^)]+\) · /g, ''),
  prompts.plain
);
const [instructions, ...tasks] = read('briefs.txt').trim().split('\n\n');
assert.equal(results.length, 4);
assert.equal(new Set(results.map(r => r.reply)).size, 4);
assert.equal(new Set(results.map(r => r.condition + r.order)).size, 4);
assert.equal(grades.length, 2);
let differences = 0;
const rows = results.map(r => {
  const parts = r.answer.split(/^([ABC])$/m);
  assert.equal(parts.length, 7);
  assert.equal([parts[1], parts[3], parts[5]].join(''), r.order);
  const packet = [
    prompts[r.condition],
    instructions,
    ...(r.order === 'ABC' ? tasks : tasks.toReversed()),
  ].join('\n\n');
  assert.equal(Buffer.byteLength(packet), r.packetBytes);
  assert.equal(Buffer.byteLength(r.answer), r.answerBytes);
  const bits = grades.map(j =>
    [...'ABC']
      .map(k => {
        const cell = j[r.reply][k];
        assert.match(cell, /^[01]{8}$/);
        return cell;
      })
      .join('')
  );
  differences += [...bits[0]].filter((v, i) => v !== bits[1][i]).length;
  const points = bits.map(b => b.split('1').length - 1);
  assert.deepEqual(points, r.points);
  for (const n of [2, 4, 6])
    assert.ok(parts[n].trim().split(/\s+/).length <= 130);
  return {
    condition: r.condition,
    order: r.order,
    mean: (points[0] + points[1]) / 2,
    seconds: r.elapsedMs / 1000,
    packetBytes: r.packetBytes,
    answerBytes: r.answerBytes,
  };
});
console.table(rows);
for (const condition of ['named', 'plain']) {
  const sample = rows.filter(r => r.condition === condition);
  console.log(
    condition,
    Object.fromEntries(
      ['mean', 'seconds', 'packetBytes', 'answerBytes'].map(k => [
        k,
        sample.reduce((s, r) => s + r[k], 0) / sample.length,
      ])
    )
  );
}
console.log('Disagreements', differences, 'of', rows.length * 24);
