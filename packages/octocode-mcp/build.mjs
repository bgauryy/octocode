// Bundles the launcher (dist/index.js), which starts the native binary as the
// MCP server or the CLI, the `./native` export (dist/native.js), the cold
// registry-fallback chunk (dist/fetch-binary.js), and the bin (out/octocode-mcp),
// so a CLI call loads one file with no second module load.
import * as esbuild from 'esbuild';
import { readFileSync, realpathSync } from 'node:fs';
import { dirname, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  assertDeclaredRuntimeImports,
  launcherBuildOptions,
  publishOutputs,
} from '../../skills-dev/octocode-dev/scripts/package-build.mjs';
import { binEntry } from './scripts/bin-entry.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const launcher = 'dist/index.js';
const fetchChunk = 'dist/fetch-binary.js';
const configChunk = 'dist/native-config.js';
const startupFailureChunk = 'dist/startup-failure.js';

export async function buildLauncherBundles({
  packageRoot = __dirname,
  logLevel = 'info',
} = {}) {
  const pkg = JSON.parse(
    readFileSync(resolve(packageRoot, 'package.json'), 'utf8')
  );
  const { path: bin } = binEntry(pkg);
  // The bin is the launcher itself, not a stub that imports dist/index.js: the stub's
  // dynamic import() cost a second module load on every call. The bundle keeps the
  // `#!/usr/bin/env node` first line (npm builds its Windows .cmd shim from it).
  const baseOptions = {
    ...launcherBuildOptions(pkg),
    absWorkingDir: packageRoot,
    logLevel,
    alias: {
      '@octocodeai/config': resolve(
        packageRoot,
        '../octocode-config/src/index.ts'
      ),
    },
  };

  const externalizeColdChunks = outfile => {
    const prefix = outfile === bin ? '../dist/' : './';
    return {
      name: 'externalize-cold-chunks',
      setup(build) {
        build.onResolve({ filter: /fetch-binary\.cjs$/ }, () => ({
          path: `${prefix}fetch-binary.js`,
          external: true,
        }));
        build.onResolve({ filter: /native-config\.js$/ }, () => ({
          path: `${prefix}native-config.js`,
          external: true,
        }));
        build.onResolve({ filter: /startup-failure\.js$/ }, () => ({
          path: `${prefix}startup-failure.js`,
          external: true,
        }));
      },
    };
  };

  const bundles = await Promise.all([
    esbuild.build({
      ...baseOptions,
      stdin: {
        contents:
          "export { fetchNativeBinary } from '../octocode-native/bin/fetch-binary.cjs';\n",
        resolveDir: packageRoot,
        loader: 'js',
      },
      outfile: fetchChunk,
      banner: {
        js: "import { createRequire as __octocodeRequire } from 'node:module';\nconst require = __octocodeRequire(import.meta.url);",
      },
      write: false,
    }),
    esbuild.build({
      ...baseOptions,
      entryPoints: ['src/cli/native-config.ts'],
      outfile: configChunk,
      banner: {},
      write: false,
    }),
    esbuild.build({
      ...baseOptions,
      entryPoints: ['src/startup-failure.ts'],
      outfile: startupFailureChunk,
      banner: {},
      write: false,
    }),
    ...[
      ['src/index.ts', launcher],
      ['src/native.ts', pkg.exports['./native']],
      ['src/index.ts', bin],
    ].map(([entry, outfile]) =>
      esbuild.build({
        ...baseOptions,
        entryPoints: [entry],
        outfile,
        plugins: [externalizeColdChunks(outfile)],
        write: false,
      })
    ),
  ]);

  assertDeclaredRuntimeImports({
    metafiles: bundles.map(result => result.metafile),
    dependencies: pkg.dependencies,
    label: `${pkg.name} bundle`,
  });

  return {
    bin,
    outputs: bundles.flatMap(result =>
      result.outputFiles.map(file => ({
        ...file,
        relPath: relative(packageRoot, file.path).replaceAll('\\', '/'),
      }))
    ),
  };
}

function isMainModule() {
  if (!process.argv[1]) return false;
  try {
    return (
      realpathSync(resolve(process.argv[1])) ===
      realpathSync(fileURLToPath(import.meta.url))
    );
  } catch {
    return false;
  }
}

if (isMainModule()) {
  const { bin, outputs } = await buildLauncherBundles();
  // Other processes load these files while a build runs (the graph package, a
  // running client): each output replaces its old file whole.
  const publish = (dir, files) =>
    publishOutputs(
      resolve(__dirname, dir),
      files.map(({ path, contents }) => ({
        path,
        contents,
        ...([launcher, bin].some(
          entry => path === resolve(__dirname, entry)
        ) && {
          mode: 0o755,
        }),
      }))
    );
  const inBin = ({ path }) => path === resolve(__dirname, bin);
  publish(
    'dist',
    outputs.filter(file => !inBin(file))
  );
  publish('out', outputs.filter(inBin));
  console.log('✓ esbuild complete');
}
