import { appendFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { chart, overlap } from './chart.mjs';
import { lines, model, usd, YES } from './study.mjs';
import assert from 'node:assert/strict';
import { classify } from './live.mjs';

export function controls(dir, folder) {
  for (let index = 0; index < 4; index++)
    for (const present of [false, true]) {
      const values = [36 + index, 72 - index, 61 + index, 85 - index];
      const path = join(folder, `${index}-${present}.png`);
      writeFileSync(path, chart(values, present ? index : -1));
      const ask = (type, instructions) =>
        classify({
          queries: [
            {
              operation: 'evaluate',
              model,
              preview: true,
              maxRequests: 1,
              view: 'details',
              source: { tool: 'localFetch', query: { path } },
              questions: { target: { type, instructions } },
            },
          ],
        });
      const check = ask('noul', 'Is a red bar visible in this chart?');
      const score = check.data.answers.target.noul;
      const record = { index, present, values, score, runs: [check.run] };
      if (score >= YES) {
        const locate = ask('box', 'Locate the red bar in this chart.');
        record.location = locate.data.answers.target;
        record.runs.push(locate.run);
      }
      appendFileSync(join(dir, 'boxes.jsonl'), `${JSON.stringify(record)}\n`);
    }
}

if (import.meta.main) {
  const rows = lines(
    process.argv[2] ?? new URL('boxes.jsonl', import.meta.url)
  );
  assert.equal(rows.length, 8);
  const iou = [];
  let correct = 0;
  for (const [i, row] of rows.entries()) {
    const { index, present, values, score, location, runs } = row;
    assert.equal(index, Math.floor(i / 2));
    assert.equal(present, Boolean(i % 2));
    assert.deepEqual(values, rows[i - (i % 2)].values);
    assert(score >= 0 && score <= 1);
    const detected = score >= YES;
    assert.equal(runs.length, detected ? 2 : 1);
    assert.equal(Boolean(location), detected);
    if (present ? detected : score < 0.3) correct++;
    if (present)
      iou.push(location?.box ? overlap(values, index, location.box) : 0);
  }
  const runs = rows.flatMap(r => r.runs);
  const total = key => runs.reduce((s, r) => s + r[key], 0);
  process.stdout.write(
    `${JSON.stringify({
      correct,
      iou,
      located: iou.filter(v => v >= 0.5).length,
      calls: total('calls'),
      input: total('inputTokens'),
      output: total('outputTokens'),
      usd: usd(total('inputTokens')),
      previewMs: total('previewMs'),
      liveMs: total('liveMs'),
    })}\n`
  );
}
