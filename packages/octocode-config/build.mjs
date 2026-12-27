#!/usr/bin/env node
/**
 * Build script for @octocodeai/config.
 * Uses esbuild for the library entry's JS and tsc for its .d.ts files and for the contract hubs.
 *
 * The published package has zero runtime dependencies; build-only validation
 * is completed before esbuild emits the self-contained runtime.
 * esbuild produces a self-contained ESM file for the library entry.
 */

import * as esbuild from 'esbuild';
import { rm } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
// The workspace's own tsc, never a global one.
const tscBin = require.resolve('typescript/bin/tsc');

await rm('dist', { recursive: true, force: true });

// Library entry: self-contained ESM file (octocode-browser-tools copies dist/index.js directly).
// Consumers that bundle from source can alias @octocodeai/config to src/index.ts for tree-shaking.
await esbuild.build({
  entryPoints: ['src/index.ts'],
  outfile: 'dist/index.js',
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  // Mark all Node built-ins as external — no need to bundle them.
  external: ['node:fs', 'node:os', 'node:path', 'node:process', 'fs', 'os', 'path'],
  sourcemap: true,
});

// tsconfig.build.json: the library's declarations. tsconfig.contracts.json: the contract hubs
// ("@octocodeai/config/schema" and "/mcp"), which join @octocodeai/octocode-core with the graph
// tools' contract (packages/octocode-graph/contract). They are compiled file by file, never bundled:
// a bundle hoists core's imports above the graph registration, and core then refuses it as late.
for (const project of ['tsconfig.build.json', 'tsconfig.contracts.json'])
  execFileSync(process.execPath, [tscBin, '-p', project], { stdio: 'inherit', cwd: __dirname });

console.log('✓ @octocodeai/config built → dist/');
