import assert from 'node:assert/strict';
import { test } from 'node:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { scoreAudit } from '../audit-score.mjs';

const fixture = verdict => Array.from({ length: 13 }, (_, i) => ({
  layer: i + 1, verdict, evidence: 'private run', reason: 'private reason',
}));

test('coverage excludes inapplicable layers but cannot hide failures or unknowns', () => {
  const rows = fixture('na');
  assert.equal(scoreAudit(rows).coverage, null);
  assert.equal(scoreAudit(rows).passRate, null);
  assert.equal(scoreAudit(rows).ok, false);
  rows[0].verdict = 'unknown';
  assert.equal(scoreAudit(rows).coverage, 0);
  rows[1].verdict = 'pass';
  assert.equal(scoreAudit(rows).passRate, 1);
  assert.equal(scoreAudit(rows).ok, false);
  rows[2].verdict = 'fail';
  const result = scoreAudit(rows);
  assert.equal(result.coverage, 2 / 3);
  assert.equal(result.passRate, 1 / 2);
  assert.deepEqual(result.layers.fail, [3]);
  assert.equal(result.ok, false);
  assert.doesNotMatch(JSON.stringify(result), /private/);
});

test('require a complete matrix, unique layer IDs and verdict-specific evidence', () => {
  assert.throws(() => scoreAudit([]));
  for (const invalid of [null, { layer: 2 }, { layer: 0 }, { layer: 14 }, { layer: 1.5 },
    { verdict: 'constructor' }, { verdict: ['pass'] }, { evidence: '  ' },
    { verdict: 'unknown', reason: '' }, { verdict: 'na', reason: null }]) {
    const rows = fixture('pass');
    rows[0] = invalid && { ...rows[0], ...invalid };
    assert.throws(() => scoreAudit(rows));
  }
});

test('standalone CLI differentiates failed checks and malformed matrices without echoing contents', t => {
  const folder = mkdtempSync(join(tmpdir(), 'audit-score-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const script = fileURLToPath(new URL('../audit-score.mjs', import.meta.url));
  const file = join(folder, 'audit.json');
  const rows = fixture('pass');
  rows[6].verdict = 'na';
  for (const [text, status] of [[JSON.stringify(rows), 0], [JSON.stringify(fixture('fail')), 1],
    [JSON.stringify(fixture('unknown')), 1], ['[private', 2], ['[]', 2]]) {
    writeFileSync(file, text);
    const run = spawnSync(process.execPath, [script, file], { encoding: 'utf8', cwd: folder });
    assert.equal(run.status, status, run.stdout);
    assert.equal(JSON.parse(run.stdout).ok, !status);
    assert.doesNotMatch(run.stdout, /private/);
  }
});
