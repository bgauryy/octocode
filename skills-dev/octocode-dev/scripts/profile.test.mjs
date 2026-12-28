import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

const profileTest = fileURLToPath(new URL('./profile/profile_test.py', import.meta.url));

test('language-server profiles reject persistent or unresolved coverage gaps', { skip: !existsSync(profileTest) && 'local scripts/profile/ is not present' }, () => {
  const run = spawnSync('python3', ['-I', '-B', profileTest], { encoding: 'utf8' });
  assert.equal(run.status, 0, `${run.error ?? ''}\n${run.stdout}\n${run.stderr}`);
});
