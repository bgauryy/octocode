#!/usr/bin/env node
import * as esbuild from 'esbuild';
import { execFileSync } from 'node:child_process';
import { rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const packageRoot = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const tscBin = require.resolve('typescript/bin/tsc');

await rm(resolve(packageRoot, 'dist'), { recursive: true, force: true });

await esbuild.build({
  entryPoints: [
    resolve(packageRoot, 'src/index.ts'),
    resolve(packageRoot, 'src/mcp-server.ts'),
  ],
  outdir: resolve(packageRoot, 'dist'),
  bundle: true,
  splitting: true,
  packages: 'external',
  platform: 'node',
  format: 'esm',
  target: 'es2022',
  sourcemap: true,
});

execFileSync(
  process.execPath,
  [
    tscBin,
    '--emitDeclarationOnly',
    '--outDir',
    resolve(packageRoot, 'dist'),
    '-p',
    'tsconfig.build.json',
  ],
  { cwd: packageRoot, stdio: 'inherit' },
);

console.log('✓ @octocodeai/octocode-lean-protocols built → dist/');
