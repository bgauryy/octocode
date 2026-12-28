// Single owner of package manifest names, safe JSON reading, and minimal TOML table parsing
// shared across chunk planning, workspace discovery, Cargo crate stitching and refresh.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/** Manifest files that define package boundaries for chunking, stitching and refresh. */
export const PACKAGE_MANIFESTS = ['package.json', 'Cargo.toml'] as const;

export const PACKAGE_MANIFEST_SET: ReadonlySet<string> = new Set(
  PACKAGE_MANIFESTS
);

/** Read UTF-8 text from `file`, returning `null` if missing or unreadable. */
export function readTextSafe(file: string): string | null {
  try {
    return readFileSync(file, 'utf8');
  } catch {
    return null;
  }
}

/** Read and parse a JSON object from `file`, returning `null` on read/parse error or non-object. */
export function readJsonSafe(file: string): Record<string, unknown> | null {
  const text = readTextSafe(file);
  if (text === null) return null;
  try {
    const value: unknown = JSON.parse(text);
    return value && typeof value === 'object' && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}

/**
 * Lines inside a single TOML `[name]` table (comments stripped), up to the next `[...]` header.
 * Returns `null` when the table is absent.
 */
export function tomlTable(text: string, name: string): string | null {
  const lines = text.split(/\r?\n/).map(l => l.replace(/\s#.*$|^#.*$/, ''));
  const at = lines.findIndex(l => l.trim() === `[${name}]`);
  if (at < 0) return null;
  const end = lines.findIndex((l, i) => i > at && /^\s*\[/.test(l));
  return lines.slice(at + 1, end < 0 ? undefined : end).join('\n');
}

/** Extract a quoted string value for `key` from a TOML table slice returned by `tomlTable`. */
export function tomlString(
  table: string | null,
  key: string
): string | undefined {
  return table?.match(
    new RegExp(`^\\s*${key}\\s*=\\s*["']([^"']+)["']`, 'm')
  )?.[1];
}

/** Extract string items of an array `key = [...]` from a TOML table slice returned by `tomlTable`. */
export function tomlArray(table: string, key: string): string[] {
  return [
    ...(
      table.match(
        new RegExp(`^\\s*${key}\\s*=\\s*\\[([^\\]]*)\\]`, 'm')
      )?.[1] ?? ''
    ).matchAll(/"([^"]*)"|'([^']*)'/g),
  ].map(m => m[1] ?? m[2]);
}

/** Parsed `[package]` / `[lib]` metadata from a `Cargo.toml` string. */
export interface CargoManifestMeta {
  packageName?: string;
  libName?: string;
  libPath?: string;
}

export function parseCargoManifest(text: string): CargoManifestMeta {
  const pkg = tomlTable(text, 'package');
  const lib = tomlTable(text, 'lib');
  return {
    packageName: tomlString(pkg, 'name'),
    libName: tomlString(lib, 'name'),
    libPath: tomlString(lib, 'path'),
  };
}

/** Package name declared by `package.json` or `Cargo.toml` in `join(root, dir)`. */
export function readPackageName(root: string, dir: string): string | undefined {
  const pj = join(root, dir, 'package.json');
  if (existsSync(pj)) {
    const name = readJsonSafe(pj)?.name;
    if (typeof name === 'string' && name) return name;
  }
  const ct = join(root, dir, 'Cargo.toml');
  if (existsSync(ct)) {
    const text = readTextSafe(ct);
    if (text !== null) return parseCargoManifest(text).packageName;
  }
  return undefined;
}

/** First package manifest (`package.json` or `Cargo.toml`) present in `dir`, relative to `root`. */
export function findPackageManifest(
  root: string,
  dir: string
): string | undefined {
  return PACKAGE_MANIFESTS.map(m => (dir === '.' ? m : `${dir}/${m}`)).find(m =>
    existsSync(join(root, m))
  );
}
