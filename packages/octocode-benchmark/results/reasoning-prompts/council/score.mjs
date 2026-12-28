import { readFileSync } from 'node:fs';
import { deepStrictEqual, equal } from 'node:assert/strict';
import { isDeepStrictEqual } from 'node:util';
const read = file =>
  JSON.parse(readFileSync(new URL(file, import.meta.url), 'utf8'));
const key = read('key.json');
const ids = Object.keys(key);
const misses = reply =>
  ids.filter(id => !isDeepStrictEqual(reply?.[id], key[id]));
equal(ids.length, 10);
deepStrictEqual(misses(key), []);
deepStrictEqual(misses({}), ids);
const answers = read('answers.json');
const rows = Object.entries(answers).map(([packet, reply]) => {
  const errors = misses(reply);
  return {
    packet,
    correct: ids.length - errors.length,
    missed: errors.join(' '),
  };
});
if (process.argv.includes('--reveal')) {
  const mapping = read('mapping.json');
  deepStrictEqual(Object.keys(mapping).sort(), Object.keys(answers).sort());
  for (const row of rows) row.prompt = mapping[row.packet];
}
console.table(rows);
