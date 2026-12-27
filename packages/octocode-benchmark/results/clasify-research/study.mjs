import { readFileSync } from 'node:fs';
import {
  planSources,
  rankSources,
} from '../../../../skills/common/scripts/rank-sources.mjs';
export { YES } from '../../../../skills/common/scripts/rank-sources.mjs';

export const read = file =>
  JSON.parse(readFileSync(new URL(file, import.meta.url)));
export const topics = read('topics.json');
export const model = 'jev-1.14.0';

// Saved digests stand in for distinct excerpts during offline replay only.
export function replay(rows, questions, scores, checked = []) {
  const sources = rows.map(([ref, , digest]) => ({ ref, text: digest }));
  const inventory = { sources, questions };
  // The frozen files contain score matrices, never raw provider replies.
  // Build the same keyed fixture as the current preview for offline validation.
  const keys = Object.keys(planSources(inventory).queries[0].questions);
  const labels = Object.keys(questions);
  const units = Object.fromEntries(
    Object.entries(scores).map(([id, cells]) => [
      id,
      Object.fromEntries(keys.map((key, i) => [key, cells[labels[i]]])),
    ])
  );
  const data = {
    units,
    coverage: { totalUnits: rows.length, answered: rows.length },
  };
  return rankSources(inventory, { results: [{ index: 0, data }] }, checked);
}
// Frozen TypeSafe list price for these runs. Output was free.
export const usd = inputTokens => (inputTokens * 0.042) / 1e6;
export const lines = path =>
  readFileSync(path, 'utf8')
    .trim()
    .split('\n')
    .map(line => JSON.parse(line));
