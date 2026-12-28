#!/usr/bin/env node
// Build @octocodeai/config in memory. Readers of the contract hubs include
// running MCP clients and dev scripts, even while another build is in progress.
import * as esbuild from 'esbuild';
import { join } from 'node:path';
import ts from 'typescript';
import { isMainModule } from '../../skills-dev/octocode-dev/scripts/lib/entrypoint.mjs';
import { publishOutputs } from '../../skills-dev/octocode-dev/scripts/package-build.mjs';

function check(diagnostics) {
  const errors = diagnostics.filter(
    d => d.category === ts.DiagnosticCategory.Error
  );
  if (errors.length)
    throw new Error(
      ts.formatDiagnostics(errors, {
        getCanonicalFileName: name => name,
        getCurrentDirectory: ts.sys.getCurrentDirectory,
        getNewLine: () => ts.sys.newLine,
      })
    );
}

// Emit to the final paths so the declaration maps keep their relative sources.
// Keep files separate: bundling the contract hubs hoists core's imports before
// graph registration, which core then refuses as late.
function compile(project) {
  const config = ts.getParsedCommandLineOfConfigFile(
    project,
    {},
    {
      ...ts.sys,
      onUnRecoverableConfigFileDiagnostic: error => check([error]),
    }
  );
  check(config.errors);
  const program = ts.createProgram(config.fileNames, config.options);
  check(ts.getPreEmitDiagnostics(program));
  const files = [];
  const result = program.emit(undefined, (path, contents) =>
    files.push({ path, contents })
  );
  check(result.diagnostics);
  if (result.emitSkipped)
    throw new Error(`No TypeScript output for ${project}`);
  return files;
}

export async function buildConfig(root) {
  const dist = join(root, 'dist');
  // Browser tools copy this self-contained entry directly.
  const { outputFiles } = await esbuild.build({
    absWorkingDir: root,
    entryPoints: ['src/index.ts'],
    outfile: 'dist/index.js',
    bundle: true,
    platform: 'node',
    format: 'esm',
    target: 'node24',
    external: [
      'node:fs',
      'node:os',
      'node:path',
      'node:process',
      'fs',
      'os',
      'path',
    ],
    sourcemap: true,
    write: false,
  });
  publishOutputs(dist, [
    ...outputFiles,
    ...compile(join(root, 'tsconfig.build.json')),
    ...compile(join(root, 'tsconfig.contracts.json')),
  ]);
}

if (isMainModule(import.meta.url)) {
  await buildConfig(import.meta.dirname);
  console.log('✓ @octocodeai/config built → dist/');
}
