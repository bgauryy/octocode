import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { makeScratch, scratchWorkspace } from '../scripts/lib/report/scratch.mjs';

test('report test runs are isolated under the calling skill and cleaned independently', t => {
  const owner = basename(resolve(import.meta.dirname, '..'));
  const expected = join(scratchWorkspace(), '.octocode', 'tmp', owner);
  const [a, cleanA] = makeScratch('report-');
  const [b, cleanB] = makeScratch('report-');
  t.after(cleanA);
  t.after(cleanB);
  assert.equal(dirname(a), expected);
  assert.equal(dirname(b), expected);
  assert.notEqual(a, b);
  cleanA();
  assert.equal(existsSync(a), false);
  assert.equal(existsSync(b), true);
});
