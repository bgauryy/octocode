#!/usr/bin/env node
// Build helpers of the published Node package (`octocode-mcp`, the MCP server
// and the CLI): the launcher bundle options, the bundle's externals, the
// build-time check that every external runtime import is a declared
// dependency, and the shared docs copy.
//
//   node package-build.mjs docs <outDir>    copy only repo docs/ to <cwd>/<outDir>/docs
//   node package-build.mjs stage <outDir>   stage repo skills/ and docs/ (octocode-mcp build & prepack)
import { isMainModule } from './lib/entrypoint.mjs';
import { ROOT } from './lib/workspaces.mjs';
import { stageSkills } from '../../../packages/octocode-mcp/scripts/stage-skills.mjs';
import { createHash } from 'node:crypto';
import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { builtinModules } from 'node:module';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { threadId } from 'node:worker_threads';

const nodeBuiltins = new Set([...builtinModules, ...builtinModules.map(name => `node:${name}`)]);

/**
 * What a package bundle keeps external: Node built-ins and the package's
 * published runtime dependencies, so consumers install those from the
 * manifest and the bundle stays an interface, not a partial copy of them.
 */
function packageExternals(pkg) {
  return [
    ...nodeBuiltins,
    ...Object.keys(pkg.dependencies ?? {}),
  ];
}

/**
 * The esbuild options of the Node launcher bundles. The target is the oldest Node
 * `engines.node` admits, so the bundle runs on every Node the manifest allows.
 * `__OCTOCODE_NATIVE_VERSION__` is the pinned platform package version the
 * launcher fetches when npm skipped it. The bundled native scripts are
 * CommonJS: the banner gives them `require`, resolved from the bundle, so they
 * find the installed per-platform package.
 */
export function launcherBuildOptions(pkg) {
  const node = /\d+/.exec(pkg.engines?.node ?? '')?.[0];
  if (!node) throw new Error(`${pkg.name}: engines.node names no Node major`);
  const nativeVersions = new Set(
    Object.entries(pkg.optionalDependencies ?? {})
      .filter(([name]) => name.startsWith('@octocodeai/octocode-native-'))
      .map(([, version]) => version)
  );
  if (nativeVersions.size !== 1) {
    throw new Error(`${pkg.name}: optionalDependencies must pin one platform package version`);
  }
  return {
    bundle: true,
    platform: 'node',
    target: `node${node}`,
    format: 'esm',
    minify: true,
    treeShaking: true,
    metafile: true,
    external: packageExternals(pkg),
    define: {
      __OCTOCODE_BUNDLED__: 'true',
      __OCTOCODE_NATIVE_VERSION__: JSON.stringify([...nativeVersions][0]),
    },
    banner: {
      js: "#!/usr/bin/env node\nimport { createRequire as __octocodeRequire } from 'node:module';\nconst require = __octocodeRequire(import.meta.url);",
    },
    logLevel: 'info',
  };
}

function packageName(specifier) {
  const parts = specifier.split('/');
  return specifier.startsWith('@') ? parts.slice(0, 2).join('/') : parts[0];
}

function undeclaredExternalRuntimeImports(metafiles, dependencies = {}) {
  const declared = new Set(Object.keys(dependencies));
  const externalPackages = new Set();

  for (const metafile of metafiles) {
    for (const output of Object.values(metafile.outputs)) {
      for (const imported of output.imports) {
        if (!imported.external) continue;
        const specifier = imported.path;
        if (
          specifier.startsWith('.') ||
          specifier.startsWith('/') ||
          nodeBuiltins.has(specifier)
        ) {
          continue;
        }
        externalPackages.add(packageName(specifier));
      }
    }
  }

  return [...externalPackages].filter(name => !declared.has(name)).toSorted((a, b) => a.localeCompare(b));
}

export function assertDeclaredRuntimeImports({
  metafiles,
  dependencies,
  label = 'bundle',
}) {
  const undeclared = undeclaredExternalRuntimeImports(metafiles, dependencies);
  if (undeclared.length > 0) {
    throw new Error(
      `${label} has undeclared external runtime import(s): ${undeclared.join(', ')}`
    );
  }
}

/**
 * Make `dir` hold exactly `outputs` (`{path, contents, mode?}`, each `path` inside `dir`) while other processes load
 * from it: every output is written whole to a folder beside `dir` first, then renamed over its old file, and files the
 * build no longer emits go last. A failed build leaves the old files as they were.
 */
export function publishOutputs(dir, outputs) {
  const staging = join(dirname(dir), `.${basename(dir)}-${process.pid}`);
  try {
    const ready = outputs.map(({ path, contents, mode }) => {
      const name = relative(dir, path);
      if (name.startsWith('..') || isAbsolute(name)) throw new Error(`build output ${path} is outside ${dir}`);
      const staged = join(staging, name);
      mkdirSync(dirname(staged), { recursive: true });
      writeFileSync(staged, contents);
      if (mode !== undefined) chmodSync(staged, mode);
      return { staged, name };
    });
    for (const { staged, name } of ready) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      renameSync(staged, join(dir, name));
    }
    const emitted = new Set(ready.map(({ name }) => name));
    for (const entry of readdirSync(dir, { withFileTypes: true, recursive: true })) {
      const path = join(entry.parentPath, entry.name);
      if (!entry.isDirectory() && !emitted.has(relative(dir, path))) rmSync(path);
    }
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

/** Where a bundled doc's links to files outside `docs/` resolve once shipped. */
export const REPO_BLOB_URL = 'https://github.com/bgauryy/octocode/blob/main/';

/**
 * Rewrite one Markdown file's relative links that leave `docs/` (for example
 * `../packages/x/README.md#a`) to the repository URL, so they still resolve
 * from the package's `dist/docs` copy. Links inside `docs/` stay relative.
 */
export function rewriteEscapingLinks(markdown, docPath, sourceDocs, root = ROOT) {
  return markdown.replace(/\]\(([^)\s]+)\)/g, (match, target) => {
    if (/^(?:[a-z][a-z0-9+.-]*:|#|\/)/i.test(target)) return match;
    const [file, fragment = ''] = target.split(/(?=#)/);
    const absolute = resolve(dirname(docPath), file);
    const inside = relative(sourceDocs, absolute);
    if (!inside.startsWith('..')) return match;
    const repoPath = relative(root, absolute).split(sep).join('/');
    return `](${REPO_BLOB_URL}${repoPath}${fragment})`;
  });
}

const markdownFiles = dir =>
  readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return markdownFiles(path);
    return entry.name.endsWith('.md') ? [path] : [];
  });

function computeTreeDigest(rootDir, extra = '') {
  const hash = createHash('sha256');
  if (extra) hash.update(`extra\0${extra}\n`);
  const stack = [{ dir: rootDir, rel: '' }];
  while (stack.length) {
    const { dir, rel } = stack.pop();
    const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name < b.name ? -1 : a.name > b.name ? 1 : 0
    );
    const subdirs = [];
    for (const entry of entries) {
      const fullPath = join(dir, entry.name);
      const entryRel = rel ? `${rel}/${entry.name}` : entry.name;
      const stat = lstatSync(fullPath);
      const kind = stat.isDirectory() ? 'd' : stat.isFile() ? 'f' : stat.isSymbolicLink() ? 'l' : 'o';
      hash.update(`${kind}\0${entryRel}\0${stat.size}\0${Math.trunc(stat.mtimeMs)}\n`);
      if (stat.isDirectory()) subdirs.push({ dir: fullPath, rel: entryRel });
    }
    for (let i = subdirs.length - 1; i >= 0; i--) stack.push(subdirs[i]);
  }
  return hash.digest('hex');
}

function readStamp(stampPath) {
  if (!existsSync(stampPath)) return null;
  try {
    const parsed = JSON.parse(readFileSync(stampPath, 'utf8'));
    if (parsed && typeof parsed.inputDigest === 'string' && typeof parsed.outputDigest === 'string') {
      return parsed;
    }
  } catch {
    // Corrupt or partial stamp triggers a clean rebuild.
  }
  return null;
}

function writeStamp(stampPath, stamp) {
  const tmpPath = `${stampPath}.${process.pid}.${threadId}.tmp`;
  try {
    mkdirSync(dirname(stampPath), { recursive: true });
    writeFileSync(tmpPath, `${JSON.stringify(stamp)}\n`);
    renameSync(tmpPath, stampPath);
  } catch {
    try {
      rmSync(tmpPath, { force: true });
    } catch {
      // Best-effort cleanup of temp stamp file.
    }
  }
}

/** Copy the shared repo `docs/` into `<packageRoot>/<outDir>/docs`. */
export function bundleDocs(
  packageRoot,
  outDir,
  root = ROOT,
  { stampDir = resolve(root) === resolve(ROOT) ? join(ROOT, '.octocode', 'tmp', 'bundle-docs') : null } = {}
) {
  const sourceDocs = join(root, 'docs');
  if (!existsSync(sourceDocs)) {
    throw new Error(`Shared documentation directory is missing: ${sourceDocs}`);
  }
  const outputDocs = join(packageRoot, outDir, 'docs');
  const stampPath = stampDir
    ? join(stampDir, `${createHash('sha256').update(resolve(outputDocs)).digest('hex').slice(0, 16)}.json`)
    : null;
  const inputDigest = stampPath ? computeTreeDigest(sourceDocs, REPO_BLOB_URL) : null;
  if (stampPath && lstatSync(outputDocs, { throwIfNoEntry: false })?.isDirectory()) {
    const stamp = readStamp(stampPath);
    if (stamp?.inputDigest === inputDigest && computeTreeDigest(outputDocs) === stamp.outputDigest) {
      return outputDocs;
    }
  }
  rmSync(outputDocs, { recursive: true, force: true });
  cpSync(sourceDocs, outputDocs, { recursive: true });
  for (const output of markdownFiles(outputDocs)) {
    const source = join(sourceDocs, relative(outputDocs, output));
    writeFileSync(output, rewriteEscapingLinks(readFileSync(output, 'utf8'), source, sourceDocs, root));
  }
  if (stampPath) {
    writeStamp(stampPath, { inputDigest, outputDigest: computeTreeDigest(outputDocs) });
  }
  return outputDocs;
}

/**
 * What every published Node package ships from the repository: the public skills, staged into
 * `<packageRoot>/skills`, and `docs/`, bundled into `<packageRoot>/<outDir>/docs`. Build and prepack
 * run it, so any build or pack carries the current skills and docs, never stale or missing ones.
 */
export function stagePackage(packageRoot, outDir, root = ROOT) {
  const skills = join(packageRoot, 'skills');
  stageSkills(join(root, 'skills'), skills);
  return { skills, docs: bundleDocs(packageRoot, outDir, root) };
}

if (isMainModule(import.meta.url)) {
  const [command, outDir] = process.argv.slice(2);
  const usage = 'Usage: node package-build.mjs docs <outDir>\n       node package-build.mjs stage <outDir>';
  if (command === '--help' || command === '-h') {
    console.log(`${usage}\ndocs copies only the repository docs/ into <cwd>/<outDir>/docs. stage stages repo skills/ into <cwd>/skills and bundles docs/ into <cwd>/<outDir>/docs (octocode-mcp build and prepack run stage dist). Exit 0 on success, 2 on invalid input.`);
    process.exit(0);
  }
  if (!['docs', 'stage'].includes(command) || !outDir) {
    console.error(usage);
    process.exit(2);
  }
  if (command === 'docs') console.log(`✓ docs bundled → ${bundleDocs(process.cwd(), outDir)}`);
  else {
    const { skills, docs } = stagePackage(process.cwd(), outDir);
    console.log(`✓ skills staged → ${skills}\n✓ docs bundled → ${docs}`);
  }
}
