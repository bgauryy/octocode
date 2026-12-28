import { join, relative, resolve } from 'node:path';
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { fresh, pool, sha } from './pools.mjs';
import { read, lines } from '../study.mjs';
const ordered = (list, salt) =>
  [...list].sort((a, b) => sha(salt + a.ref).localeCompare(sha(salt + b.ref)));
const ids = 'ABCDEFGHIJKL';
export const keys = rows => Array.from(ids.slice(0, rows.length));
export const byId = rows =>
  Object.fromEntries(keys(rows).map((key, i) => [key, rows[i]]));
export function textTasks(domain, rows) {
  const labels = Object.keys(fresh[domain]);
  return Array.from({ length: 20 }, (_, index) => {
    const label = labels[index % labels.length];
    const choices = ordered(
      labels.flatMap(k =>
        rows.filter(r => r.label === k).slice(index * 2, index * 2 + 2)
      ),
      'cards1:'
    );
    assert.equal(choices.length, 12);
    return {
      domain,
      index,
      choices,
      label,
      question: fresh[domain][label],
      gold: keys(choices).filter((key, i) => choices[i].label === label),
    };
  });
}
export function imageTasks(domain, rows) {
  const list = ordered(
    rows.filter(r => r.domain === domain),
    'picture2:'
  );
  assert.equal(list.length, 16);
  return list.map((target, index) => {
    const distractors = list.filter(
      r => r !== target && (domain === 'figure' || r.label === target.label)
    );
    const choices = ordered(distractors, `distract:${target.ref}`).slice(0, 3);
    choices.splice((index * 3 + 1) % 4, 0, target);
    const question =
      domain === 'figure'
        ? 'Which paper title matches this research figure?'
        : 'Which description names the illustrated object?';
    return {
      domain,
      index,
      choices,
      target,
      question,
      gold: [ids[choices.indexOf(target)]],
    };
  });
}
export function tasks(domain, dir) {
  if (Object.hasOwn(fresh, domain))
    return textTasks(
      domain,
      [1, 2].flatMap(p => pool(dir, `${domain}-${p}.json`))
    );
  const records = lines(join(dir, 'visuals.jsonl'));
  const lock = read('fresh/visuals.json');
  assert.deepEqual(
    records.map(({ text, ...row }) => row),
    lock
  );
  for (const row of records) assert.equal(sha(row.text), row.digest);
  return imageTasks(domain, records).map(t => {
    const path = relative(process.cwd(), resolve(dir, t.target.path));
    const image = readFileSync(path);
    assert.equal(sha(image), t.target.image);
    return { ...t, path, image };
  });
}
