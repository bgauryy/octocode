// A fresh result directory is named for the build's local calendar day, the day the person who ran it sees.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { basename, join } from 'node:path';
import test from 'node:test';
import { tempDir } from './test-tmp.mjs';

const module = new URL('../src/runtime/lib/run-output.ts', import.meta.url).href;

// freshOut in a process whose local time zone is `tz`, at the instant `at`, from a scratch working directory.
function freshOutIn(tz, at) {
  const cwd = tempDir('run-output-');
  const r = spawnSync(process.execPath, ['--input-type=module', '-e', `import { freshOut } from ${JSON.stringify(module)}; console.log(freshOut(${JSON.stringify(join(cwd, 'proj'))}, new Date(${JSON.stringify(at)})));`], { cwd, encoding: 'utf8', env: { ...process.env, TZ: tz, WORKSPACE_ROOT: '' } });
  assert.equal(r.status, 0, r.stderr);
  return basename(r.stdout.trim());
}

test('a result directory takes the local date, also where the UTC date differs', () => {
  // 22:00 UTC is already the next day at UTC+14; 05:00 UTC is still the previous day at UTC−11.
  assert.match(freshOutIn('Pacific/Kiritimati', '2030-01-01T22:00:00Z'), /^2030-01-02-proj-/);
  assert.match(freshOutIn('Pacific/Pago_Pago', '2030-01-01T05:00:00Z'), /^2029-12-31-proj-/);
  assert.match(freshOutIn('UTC', '2030-01-01T05:00:00Z'), /^2030-01-01-proj-/);
});
