import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
const moduleDir =
  process.env.RECIPE_TEST_ROOT ||
  join(import.meta.dirname, '../../dist/engine/cdp-checks');
const recipes = [
  'storage-measure-check',
  'network-conditions-check',
  'coverage-check',
  'stealth-check',
];
function check(recipe, scenario) {
  const result = spawnSync(
    process.execPath,
    [
      join(import.meta.dirname, 'recipe-readiness-fixture.mjs'),
      recipe,
      scenario,
      moduleDir,
    ],
    {
      encoding: 'utf8',
      timeout: 10000,
      env: {
        ...process.env,
        MEASURE_URL: 'https://fixture.test/',
        NETCOND_URL: 'https://fixture.test/',
        COVERAGE_URL: 'https://fixture.test/',
        STEALTH_CHECK_URL: 'https://fixture.test/',
      },
    }
  );
  assert.equal(
    result.status,
    0,
    result.error?.message || result.stderr || result.stdout
  );
  const line = result.stdout
    .split('\n')
    .find(row => row.startsWith('RECIPE_RESULT '));
  assert.ok(line, result.stdout);
  return JSON.parse(line.slice('RECIPE_RESULT '.length));
}
for (const recipe of recipes) {
  test(`${recipe} honors the owning load deadline`, () => {
    const result = check(recipe, 'timeout');
    if (recipe === 'network-conditions-check') {
      assert.equal(result.error, null);
      assert.equal(result.finishedBeforeDocumentLoad, false);
    } else assert.match(result.error ?? '', /load.*timed out|load.*timeout/i);
    assert.equal(result.pendingLoads, 0);
  });
  test(`${recipe} releases readiness listeners for same-document navigation`, () => {
    const result = check(recipe, 'same');
    assert.equal(result.error, null);
    assert.equal(result.listenersBeforeUnexpectedLoad, 0);
    assert.equal(result.pendingLoads, 0);
  });
  test(`${recipe} measures only after its own document load`, () => {
    const result = check(recipe, 'stale');
    assert.equal(result.error, null);
    assert.equal(result.readBeforeDocumentLoad, false);
    assert.equal(result.pendingLoads, 0);
  });
  test(`${recipe} preserves navigation refusal semantics`, () => {
    const result = check(recipe, 'refused');
    if (recipe === 'network-conditions-check') {
      assert.equal(result.error, null);
      assert.equal(result.page.loadEventReached, false);
      assert.equal(result.page.navigationError, 'net::ERR_NAME_NOT_RESOLVED');
    } else assert.match(result.error ?? '', /ERR_NAME_NOT_RESOLVED/);
    assert.equal(result.pendingLoads, 0);
  });
}
