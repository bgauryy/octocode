// Workspace contract checks: required scripts, declared internal imports, core layering,
// and expected build outputs (including staged native artifact freshness).
import fs from 'node:fs';
import path from 'node:path';
import { debugArtifacts, stagedNativeArtifacts, staleArtifacts } from '../artifact-freshness.mjs';
import { OWN_SCRIPTS, ROOT, collectInternalDependencies, getWorkspaceMap, readJson } from './workspaces.mjs';

// The launcher bundles config and loads native at runtime. Config's contract
// generator imports mcp-to-cli/presentation only during development.
const CORE_LAYERING = {
  '@octocodeai/mcp-to-cli': {},
  '@octocodeai/config': { devOnly: ['@octocodeai/mcp-to-cli'] },
  '@octocodeai/octocode-native': {},
  // It bundles native's launcher scripts and installs only the binary of its
  // platform (`optionalDependencies` on the per-platform packages).
  '@octocodeai/octocode-mcp': { allowed: ['@octocodeai/config', '@octocodeai/octocode-native'] },
};
// Fields npm installs for a consumer; a private workspace never reaches npm.
const RUNTIME_DEPENDENCY_FIELDS = ['dependencies', 'peerDependencies', 'optionalDependencies'];

function sourceFiles(root) {
  const skippedDirectories = new Set([
    '.git', '.yarn', 'coverage', 'dist', 'node_modules', 'npm', 'out', 'target',
  ]);
  const extensions = new Set(['.cjs', '.cts', '.js', '.jsx', '.mjs', '.mts', '.ts', '.tsx']);
  const files = [];

  function visit(directory) {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      if (entry.isDirectory() && skippedDirectories.has(entry.name)) continue;
      const absolutePath = path.join(directory, entry.name);
      if (entry.isDirectory()) visit(absolutePath);
      else if (extensions.has(path.extname(entry.name))) files.push(absolutePath);
    }
  }

  visit(root);
  return files;
}

function importedPackageNames(source) {
  const names = new Set();
  const pattern = /(?:\bfrom\s*|\bimport\s+|\bimport\s*\(|\brequire\s*\()\s*['"]([^'".][^'"]*)['"]/g;
  for (const match of source.matchAll(pattern)) {
    const specifier = match[1];
    const segments = specifier.split('/');
    names.add(specifier.startsWith('@') ? segments.slice(0, 2).join('/') : segments[0]);
  }
  return names;
}

function checkDeclaredInternalImports(workspaces) {
  const workspaceMap = getWorkspaceMap(workspaces);
  const failures = [];

  for (const workspace of workspaces.filter(candidate => candidate.kind !== 'native-platform')) {
    const declared = collectInternalDependencies(workspace, workspaceMap);
    const workspaceRoot = path.join(ROOT, workspace.location);
    for (const filePath of sourceFiles(workspaceRoot)) {
      const source = fs.readFileSync(filePath, 'utf8');
      for (const importedName of importedPackageNames(source)) {
        if (
          workspaceMap.has(importedName) &&
          importedName !== workspace.name &&
          !declared.has(importedName)
        ) {
          failures.push(
            `${path.relative(ROOT, filePath)} imports undeclared workspace package ${importedName}`
          );
        }
      }
    }
  }

  if (failures.length > 0) {
    console.error('Workspace dependency declaration check failed:');
    for (const failure of [...new Set(failures)].sort()) console.error(`- ${failure}`);
    process.exit(1);
  }
}

function layeringFailures(workspaces) {
  const workspaceMap = getWorkspaceMap(workspaces);
  const failures = [];
  for (const [name, { allowed = [], devOnly = [] }] of Object.entries(CORE_LAYERING)) {
    const workspace = workspaceMap.get(name);
    if (!workspace) continue;
    for (const dependency of collectInternalDependencies(workspace, workspaceMap)) {
      // Native owns its per-platform binary packages.
      if (workspaceMap.get(dependency).kind === 'native-platform') continue;
      if (devOnly.includes(dependency)) {
        for (const field of RUNTIME_DEPENDENCY_FIELDS) {
          if (Object.hasOwn(workspace.packageJson[field] ?? {}, dependency)) {
            failures.push(`${name} must not depend on ${dependency} in ${field}; use devDependencies only`);
          }
        }
        continue;
      }
      if (!allowed.includes(dependency)) {
        failures.push(`${name} must not depend on ${dependency}; allowed: ${allowed.join(', ') || 'no workspace package'}`);
      }
    }
  }
  return [...failures, ...privateRuntimeFailures(workspaces)];
}

/** A published workspace whose consumers would have to install a private one. */
function privateRuntimeFailures(workspaces) {
  const privateNames = new Set(workspaces.filter(ws => ws.packageJson.private).map(ws => ws.name));
  return workspaces.filter(ws => !ws.packageJson.private).flatMap(ws => RUNTIME_DEPENDENCY_FIELDS.flatMap(field =>
    Object.keys(ws.packageJson[field] ?? {}).filter(dependency => privateNames.has(dependency)).map(dependency =>
      `${ws.name} is published but its ${field} names private ${dependency}; bundle it and declare it in devDependencies`)));
}

export function checkLayering(workspaces) {
  const failures = layeringFailures(workspaces);
  if (failures.length > 0) {
    console.error('Workspace layering check failed:');
    for (const failure of failures) console.error(`- ${failure}`);
    process.exit(1);
  }
}

export function checkRequiredScripts(workspaces) {
  const failures = [];

  for (const workspace of workspaces) {
    const availableScripts = workspace.packageJson.scripts || {};
    for (const requiredScript of workspace.requiredScripts) {
      if (!availableScripts[requiredScript]) {
        failures.push(
          `${workspace.location} is missing required script "${requiredScript}"`
        );
      }
    }
    if (availableScripts.verify && !availableScripts[OWN_SCRIPTS.verify]) {
      failures.push(
        `${workspace.location} has "verify" but not "${OWN_SCRIPTS.verify}" (the gate without oxlint, which repo-wide verify runs)`
      );
    }
  }

  if (failures.length > 0) {
    console.error('Workspace contract check failed:');
    for (const failure of failures) {
      console.error(`- ${failure}`);
    }
    process.exit(1);
  }

  checkDeclaredInternalImports(workspaces);
}

/**
 * Staged native artifacts built for another version or contract; with `all` (the release check),
 * also debug builds, which `build:dev` stages for the host and the local check accepts.
 */
function nativeArtifactFailures(options) {
  const artifacts = stagedNativeArtifacts(path.join(ROOT, 'packages/octocode-native/npm'), options);
  if (artifacts.length === 0) return options.all ? [] : ['Host native binary is missing; run build:dev.'];
  const { fingerprint } = readJson(path.join(ROOT, 'packages/octocode-config/contract/tool-contract.json'));
  const { version } = readJson(path.join(ROOT, 'packages/octocode-native/package.json'));
  const stale = staleArtifacts(artifacts, fingerprint, version).map(
    file => `${path.relative(ROOT, file)} is stale for ${version} / contract ${fingerprint.slice(0, 12)}; rebuild with ${options.all ? 'build:publish before publishing' : 'build:dev'}`
  );
  const debug = options.all ? debugArtifacts(artifacts).map(
    file => `${path.relative(ROOT, file)} is a debug build (build:dev stages one); rebuild with build:publish before publishing`
  ) : [];
  return [...stale, ...debug];
}

export function checkBuildOutputs(workspaces, options = {}) {
  const failures = [];

  for (const workspace of workspaces) {
    for (const relativeOutputPath of workspace.expectedOutputs) {
      const absoluteOutputPath = path.join(ROOT, workspace.location, relativeOutputPath);
      if (!fs.existsSync(absoluteOutputPath)) {
        failures.push(
          `${workspace.location} is missing expected build output ${relativeOutputPath}`
        );
      }
    }
  }
  if (workspaces.some(workspace => workspace.name === '@octocodeai/octocode-native')) {
    failures.push(...nativeArtifactFailures(options));
  }

  if (failures.length > 0) {
    console.error('Build output verification failed:');
    for (const failure of failures) {
      console.error(`- ${failure}`);
    }
    process.exit(1);
  }
}
