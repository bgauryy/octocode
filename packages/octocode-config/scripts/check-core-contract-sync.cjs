'use strict';
// Run the real generator in an isolated install. The enforcement fingerprint
// alone intentionally excludes instructions, examples and published schemas.
const { execFileSync } = require('node:child_process');
const {
  cpSync,
  existsSync,
  symlinkSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} = require('node:fs');
const { join, resolve } = require('node:path');

const config = resolve(__dirname, '..');
const name = '@octocodeai/octocode-core';
const readPackage = dir =>
  JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));

function corePin(manifest) {
  const version = manifest.dependencies?.[name];
  if (
    typeof version !== 'string' ||
    !/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(version)
  ) {
    throw new Error(
      `Expected an exact ${name} version in config dependencies.`
    );
  }
  return version;
}

function verifyInstall(source, root, version) {
  const actual = readPackage(join(root, 'node_modules', name));
  if (actual.name !== name || actual.version !== version) {
    throw new Error(
      `Expected ${name}@${version}, installed ${actual.name}@${actual.version}.`
    );
  }
  // The presentation module is workspace source, independent of the installed core.
  const library = join(root, 'node_modules/@octocodeai/mcp-to-cli');
  if (!existsSync(library)) symlinkSync(resolve(config, '../mcp-to-cli'), library, 'junction');
  // A copied entry point resolves imports inside the clean install. Running
  // the checkout's generator directly would read the workspace override. The
  // graph contract keeps its place beside config, where src/contracts reads it.
  const copy = join(root, 'octocode-config');
  for (const dir of [
    'scripts',
    'src/contracts',
    'contract',
    '../octocode-graph/contract',
  ]) {
    cpSync(join(source, dir), join(copy, dir), { recursive: true });
  }
  execFileSync(
    process.execPath,
    ['scripts/generate-tool-contract.ts', '--check=fast'],
    {
      cwd: copy,
      stdio: 'pipe',
    }
  );
}

function main(args) {
  const version = corePin(readPackage(config));
  const packed =
    args.length === 2 && args[0] === '--packed' && args[1].endsWith('.tgz');
  const published =
    !args.length || (args.length === 1 && args[0] === '--published');
  if (!published && !packed)
    throw new Error('Expected --published or --packed <core.tgz>.');
  const spec = packed ? resolve(args[1]) : `${name}@${version}`;
  const parent = resolve(config, '../../.octocode/tmp/contract-sync');
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, 'install-'));
  try {
    console.log(
      `contract-sync: checking ${packed ? 'packed candidate' : 'published package'} ${spec}`
    );
    writeFileSync(
      join(root, 'package.json'),
      JSON.stringify({ private: true, type: 'module' })
    );
    execFileSync(
      'npm',
      [
        'install',
        '--prefix',
        root,
        '--workspaces=false',
        '--ignore-scripts',
        '--no-save',
        '--no-audit',
        '--no-fund',
        '--loglevel=error',
        spec,
      ],
      { cwd: root, stdio: 'inherit' }
    );
    verifyInstall(config, root, version);
    console.log(
      `contract-sync: ${name}@${version} matches all generated JSON and Rust headers.`
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

module.exports = { corePin, verifyInstall };
if (require.main === module) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error('contract-sync:', error.message);
    process.exitCode = 1;
  }
}
