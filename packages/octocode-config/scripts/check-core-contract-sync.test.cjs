'use strict';
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { spawnSync } = require('node:child_process');
const { mkdtempSync, mkdirSync, writeFileSync, rmSync } = require('node:fs');
const { join } = require('node:path');
const { tmpdir } = require('node:os');
const { corePin, verifyInstall } = require('./check-core-contract-sync.cjs');

const name = '@octocodeai/octocode-core';
test('the consumer owns the release pin, even with a local override', () => {
  for (const version of [
    undefined,
    'latest',
    '^1.0.0',
    'file:../core',
    'workspace:*',
  ]) {
    assert.throws(
      () =>
        corePin({
          dependencies: { [name]: version },
          resolutions: { [name]: '1.0.0' },
        }),
      /exact/
    );
  }
  assert.equal(
    corePin({ dependencies: { [name]: '1.0.0-rc.1' } }),
    '1.0.0-rc.1'
  );
});

test('isolated core must match the pin and regenerate the served catalog', t => {
  const root = mkdtempSync(join(tmpdir(), 'core-parity-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const source = join(root, 'source');
  const install = join(root, 'isolated');
  const pkg = join(install, 'node_modules', name);
  mkdirSync(pkg, { recursive: true });
  for (const dir of [
    'scripts',
    'src/contracts',
    'contract',
    '../octocode-graph/contract',
  ]) {
    mkdirSync(join(source, dir), { recursive: true });
  }
  writeFileSync(
    join(source, '../octocode-graph/contract/index.ts'),
    'export const joined = true;'
  );
  writeFileSync(
    join(source, 'src/contracts/schema.ts'),
    "export { joined } from '../../../octocode-graph/contract/index.ts';"
  );
  const manifest = (id, version) =>
    writeFileSync(
      join(pkg, 'package.json'),
      JSON.stringify({ name: id, version })
    );
  manifest(name, '1.0.1');
  assert.throws(() => verifyInstall(source, install, '1.0.0'), /1\.0\.1/);
  manifest('unrelated', '1.0.0');
  assert.throws(() => verifyInstall(source, install, '1.0.0'), /unrelated/);
  manifest(name, '1.0.0');
  writeFileSync(join(pkg, 'index.js'), "module.exports = 'actual';");
  writeFileSync(
    join(source, 'scripts/generate-tool-contract.ts'),
    `
    import { readFileSync } from 'node:fs';
    import actual from '@octocodeai/octocode-core';
    import '../src/contracts/schema.ts';
    if (!process.argv.includes('--check=fast') || actual !== readFileSync('contract/cli-presentation.json','utf8')) throw Error('presentation drift');
  `
  );
  const catalog = join(source, 'contract/cli-presentation.json');
  writeFileSync(catalog, 'actual');
  verifyInstall(source, install, '1.0.0');
  writeFileSync(catalog, 'stale');
  assert.throws(
    () => verifyInstall(source, install, '1.0.0'),
    /presentation drift/
  );
});

test('the published gate cannot be redirected to a candidate archive', () => {
  const check = spawnSync(
    process.execPath,
    [
      join(__dirname, 'check-core-contract-sync.cjs'),
      '--published',
      '--packed',
      'candidate.tgz',
    ],
    { encoding: 'utf8' }
  );
  assert.equal(check.status, 1);
  assert.match(check.stderr, /Expected --published or --packed/);
});
