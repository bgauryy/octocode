import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
import { classifyTexts } from '../live.mjs';
import { topics, read } from '../study.mjs';
export const fresh = { github: read('fresh/topics.json'), arxiv: topics.arxiv };
export const sha = x => createHash('sha256').update(x).digest('hex');
export const locks = read('fresh/lock.json');
export function pool(dir, file) {
  const rows = JSON.parse(readFileSync(join(dir, file)));
  assert.equal(rows.length, 120);
  assert.equal(
    sha(JSON.stringify(rows.map(r => [r.ref, r.label, r.text]))),
    locks[file]
  );
  for (const r of rows) assert.equal(sha(r.text), r.digest);
  return rows;
}
export function countTokens(dir) {
  const require = createRequire(resolve(dir, 'package.json'));
  const { encode } = require('gpt-tokenizer/encoding/o200k_base');
  const result = {};
  for (const file of Object.keys(locks))
    result[file] = pool(dir, file).map(r => encode(r.text).length);
  writeFileSync(
    join(dir, 'reader-tokens.json'),
    `${JSON.stringify(result)}\n`,
    { flag: 'wx' }
  );
}
if (import.meta.main) {
  const [flag, dir] = process.argv.slice(2);
  assert(flag === '--live-fresh' && dir);
  if (!existsSync(join(dir, 'reader-tokens.json'))) countTokens(dir);
  for (const file of Object.keys(locks)) {
    const output = join(dir, `result-${file}`);
    if (existsSync(output)) continue;
    const rows = pool(dir, file);
    const pending = `${output}.pending`;
    writeFileSync(pending, locks[file], { flag: 'wx' });
    const { scores, bm, usage, joinMs, bm25Ms, coverage } = classifyTexts(
      rows,
      Object.values(fresh[file.split('-')[0]]),
      { pool: true }
    );
    const result = {
      usage,
      joinMs,
      bm25Ms,
      coverage,
      rows: rows.map(({ ref, label, digest }, i) => [
        ref,
        label,
        digest,
        bm[i],
        scores[i],
      ]),
    };
    writeFileSync(output, `${JSON.stringify(result)}\n`, { flag: 'wx' });
    rmSync(pending);
    process.stdout.write(`${JSON.stringify({ file, usage, coverage })}\n`);
  }
}
