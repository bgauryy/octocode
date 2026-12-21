import { spawnSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { binEntry } from '../scripts/bin-entry.mjs';
import { checkEntrypoints } from '../scripts/check-entrypoints.mjs';

interface PackageManifest {
  name: string;
  version: string;
  bin: string | Record<string, string>;
  main?: unknown;
  files: string[];
  exports: Record<string, string>;
  scripts: { prepack: string; postinstall?: string };
  dependencies?: Record<string, string>;
  optionalDependencies: Record<string, string>;
}

interface DxtManifest {
  version: string;
  icon: string;
  server: { entry_point: string; mcp_config: { args: string[] } };
  tools: Array<{ name: string; description: string }>;
}

interface McpRegistryManifest {
  version: string;
  packages: Array<{
    identifier: string;
    version: string;
  }>;
}

const packageRoot = resolve(import.meta.dirname, '..');

function readJson<T>(relativePath: string): T {
  return JSON.parse(
    readFileSync(resolve(packageRoot, relativePath), 'utf8')
  ) as T;
}

describe('published package release contract', () => {
  const packageJson = readJson<PackageManifest>('package.json');
  const dxtManifest = readJson<DxtManifest>('manifest.json');
  const registryManifest = readJson<McpRegistryManifest>('server.json');

  it('advertises canonical MCP tool names without client prefixes', async () => {
    const { DIRECT_TOOL_DEFINITIONS } =
      await import('@octocodeai/config/schema');
    // The manifest lists every tool MCP can register, opt-in tools included:
    // ghCloneRepo stays here and is hidden at runtime unless tools.enableClone is on.
    expect(dxtManifest.tools.map(tool => tool.name).sort()).toEqual(
      DIRECT_TOOL_DEFINITIONS.map(tool => tool.name)
        .filter(name => name !== 'graphBuild' && name !== 'graphQuery')
        .sort()
    );
  });

  it('advertises the API prerequisite for clasify and the presets that list each gated tool', async () => {
    const { configFieldEnvName, TOOL_PRESETS } =
      await import('@octocodeai/config');
    const { TOOL_NAMES } = await import('@octocodeai/config/schema');
    const descriptions = new Map(
      dxtManifest.tools.map(tool => [tool.name, tool.description])
    );
    const apiEnv = configFieldEnvName('classification.api');
    const presetEnv = configFieldEnvName('tools.preset');

    // A preset never stands in for the classification key.
    expect(descriptions.get(TOOL_NAMES.CLASIFY)).toContain(
      `(conditional: requires ${apiEnv})`
    );
    for (const [name, description] of descriptions) {
      if (name === TOOL_NAMES.CLASIFY || !description.includes('(conditional:'))
        continue;
      const presets = Object.entries(TOOL_PRESETS)
        .filter(([, tools]) => tools.includes(name))
        .map(([preset]) => preset);
      expect(presets.length, name).toBeGreaterThan(0);
      expect(description).toContain(
        `, or ${presetEnv}=${presets.join(' or ')})`
      );
    }
  });

  it('keeps all published release versions synchronized', () => {
    expect(dxtManifest.version).toBe(packageJson.version);
    expect(registryManifest.version).toBe(packageJson.version);
    expect(registryManifest.packages).toContainEqual(
      expect.objectContaining({
        identifier: packageJson.name,
        version: packageJson.version,
      })
    );
  });

  it('ships the DXT icon at the declared path', () => {
    expect(packageJson.files).toContain(dxtManifest.icon);
    expect(existsSync(resolve(packageRoot, dxtManifest.icon))).toBe(true);
  });
});

describe('published launcher package', () => {
  const packageJson = readJson<PackageManifest>('package.json');
  const { path: bin } = binEntry(packageJson);

  it('refuses to pack a missing launcher entry', () => {
    const dxt = readJson<DxtManifest>('manifest.json');
    const entries = [
      ...new Set(
        [
          bin,
          packageJson.exports['./native']!,
          dxt.server.entry_point,
          ...packageJson.files.filter(
            file => file.startsWith('dist/') && file.endsWith('.js')
          ),
        ].map(entry => entry.replace(/^\.\//, ''))
      ),
    ];
    const dir = mkdtempSync(resolve(tmpdir(), 'mcp-prepack-'));
    try {
      for (const file of ['package.json', 'manifest.json']) {
        cpSync(resolve(packageRoot, file), resolve(dir, file));
      }
      cpSync(resolve(packageRoot, 'scripts'), resolve(dir, 'scripts'), {
        recursive: true,
      });
      const [node, script] = packageJson.scripts.prepack.split(' ');
      expect(node).toBe('node');
      const run = () =>
        spawnSync(process.execPath, [script!], { cwd: dir, encoding: 'utf8' });
      for (const [index, entry] of entries.entries()) {
        expect(() => checkEntrypoints(dir), entry).toThrow(
          `missing ${entries.slice(index).join(', ')}`
        );
        mkdirSync(resolve(dir, entry, '..'), { recursive: true });
        writeFileSync(
          resolve(dir, entry),
          entry === bin ? '#!/usr/bin/env node\n' : ''
        );
      }
      expect(() => checkEntrypoints(dir)).not.toThrow();
      expect(run().status).toBe(0);

      // A swapped native binary (non-Node shebang) in out/octocode-mcp must fail prepack.
      writeFileSync(resolve(dir, bin), '\x7fELFnot-a-node-stub');
      expect(() => checkEntrypoints(dir)).toThrow('#!/usr/bin/env node');
      const swappedCli = run();
      expect(swappedCli.status).toBe(1);
      expect(swappedCli.stderr).toContain('#!/usr/bin/env node');

      // A bin that names no single command must fail prepack rather than
      // packing an arbitrary entry.
      writeFileSync(resolve(dir, bin), '#!/usr/bin/env node\n');
      for (const invalid of [
        [bin],
        { a: bin, b: bin },
        '',
        { '': bin },
        { a: '' },
        null,
      ]) {
        writeFileSync(
          resolve(dir, 'package.json'),
          JSON.stringify({ ...packageJson, bin: invalid }, null, 2)
        );
        expect(() => checkEntrypoints(dir)).toThrow('"bin" must be one path');
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it('ships one command: the bin stub, the Node entry of the desktop extension, the native export', () => {
    const dxt = readJson<DxtManifest>('manifest.json');
    // One command, `octocode-mcp`, at a plain relative path, in either npm form.
    expect(binEntry(packageJson)).toEqual({
      command: 'octocode-mcp',
      path: 'out/octocode-mcp',
    });
    expect(packageJson.main).toBeUndefined();
    // No install script: a package manager that blocks scripts changes nothing.
    expect(packageJson.scripts.postinstall).toBeUndefined();
    // The desktop extension runs the Node entry with node; the bin is a
    // different file.
    expect(dxt.server.entry_point).toBe('dist/index.js');
    expect(dxt.server.mcp_config.args).toEqual(['${__dirname}/dist/index.js']);
    expect(bin).not.toBe(dxt.server.entry_point);
    for (const entry of [
      'out/octocode-mcp',
      dxt.server.entry_point,
      'dist/native.js',
      'dist/fetch-binary.js',
      'dist/native-config.js',
      'dist/startup-failure.js',
    ]) {
      expect(packageJson.files, entry).toContain(entry);
    }
    // A shipped script runs from the tarball: every module it imports ships
    // too (npm always packs package.json itself).
    const packed = new Set([...packageJson.files, 'package.json']);
    for (const script of packageJson.files.filter(file =>
      file.endsWith('.mjs')
    )) {
      const source = readFileSync(resolve(packageRoot, script), 'utf8');
      for (const [, spec] of source.matchAll(
        /from\s+['"](\.{1,2}\/[^'"]+)['"]/g
      )) {
        const shipped = relative(
          packageRoot,
          resolve(packageRoot, script, '..', spec!)
        );
        expect(packed.has(shipped), `${script} imports ${spec}`).toBe(true);
      }
    }
    // One command (the bin) and one import, the engine locator the graph package uses: no internal file is public.
    expect(packageJson.exports).toEqual({ './native': './dist/native.js' });
    expect(Object.keys(packageJson.dependencies ?? {})).toEqual([]);
    expect(
      packageJson.optionalDependencies['@typescript/native-preview']
    ).toEqual(expect.any(String));
    const nativeOptionalEntries = Object.entries(
      packageJson.optionalDependencies
    ).filter(([name]) => name !== '@typescript/native-preview');
    expect(nativeOptionalEntries.length).toBeGreaterThan(0);
    for (const [name, version] of nativeOptionalEntries) {
      expect(name).toMatch(/^@octocodeai\/octocode-native-/);
      expect(version).toBe(packageJson.version);
    }
  });
});
