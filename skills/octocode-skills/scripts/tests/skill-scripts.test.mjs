import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const scriptPath = (name) => fileURLToPath(new URL(`../${name}`, import.meta.url));

test('skill-review.mjs self-test passes', () => {
  const res = spawnSync(process.execPath, [scriptPath('skill-review.mjs'), '--self-test'], { encoding: 'utf8' });
  assert.equal(res.status, 0, `${res.stdout}${res.stderr}`);
  assert.match(res.stdout, /PASS skill-review-self-test/);
});

test('skill-sync.mjs self-test passes', () => {
  const res = spawnSync(process.execPath, [scriptPath('skill-sync.mjs'), '--self-test'], { encoding: 'utf8' });
  assert.equal(res.status, 0, `${res.stdout}${res.stderr}`);
  assert.equal(JSON.parse(res.stdout).ok, true);
});
