// Bundles the launcher (dist/index.js), which starts the native binary as the
// MCP server or the CLI, the `./native` export (dist/native.js) and the
// postinstall installer (dist/install.js); writes the bin stub
// (out/octocode-mcp) that starts the launcher; stages the public skills the
// package ships.
import * as esbuild from 'esbuild';
import { chmodSync, copyFileSync, mkdirSync, readFileSync } from 'node:fs';
import { rm } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  assertDeclaredRuntimeImports,
  launcherBuildOptions,
} from '../../skills-dev/octocode-dev/scripts/package-build.mjs';
import { stageSkills } from './scripts/stage-skills.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const pkg = JSON.parse(readFileSync('./package.json', 'utf8'));
const launcher = 'dist/index.js';

await Promise.all(
  ['dist', 'out'].map(dir => rm(dir, { recursive: true, force: true }))
);

stageSkills(
  resolve(__dirname, '..', '..', 'skills'),
  resolve(__dirname, 'skills')
);
console.log('✓ skills staged → skills/');

const bundles = await Promise.all(
  [
    ['src/index.ts', launcher],
    ['src/native.ts', pkg.exports['./native']],
    ['src/install.ts', 'dist/install.js'],
  ].map(([entry, outfile]) =>
    esbuild.build({
      ...launcherBuildOptions(pkg),
      entryPoints: [entry],
      outfile,
    })
  )
);

assertDeclaredRuntimeImports({
  metafiles: bundles.map(result => result.metafile),
  dependencies: pkg.dependencies,
  label: `${pkg.name} bundle`,
});
chmodSync(launcher, 0o755);
// The bin: a stub that imports the launcher, until postinstall replaces it.
mkdirSync(dirname(pkg.bin), { recursive: true });
copyFileSync('src/bin.mjs', pkg.bin);
chmodSync(pkg.bin, 0o755);
console.log('✓ esbuild complete');
