// Canonical filesystem containment and credential-file refusal for saved-graph operations.
import { existsSync, realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, parse, relative, resolve, sep } from 'node:path';

const ALLOWED_DOTENV = new Set([
  '.env.example',
  '.env.sample',
  '.env.template',
  '.env.dist',
]);

const CREDENTIAL_FILENAMES = new Set([
  '.npmrc',
  '.netrc',
  '.pypirc',
  'credentials.json',
]);

const CREDENTIAL_EXTENSIONS = new Set(['.pem', '.key', '.p12', '.pfx']);
const CREDENTIAL_DIRS = new Set(['.ssh', '.gnupg', '.aws']);

/** True when `child` equals `parent` or sits strictly underneath `parent`. */
export function withinPath(child: string, parent: string): boolean {
  if (child === parent) return true;
  const prefix = parent.endsWith(sep) ? parent : parent + sep;
  return child.startsWith(prefix);
}

/**
 * Resolves symlinks for `target`, walking up to the deepest existing ancestor when
 * `target` itself has not been created yet so symlinked parent directories cannot escape.
 */
export function canonicalizeTarget(target: string): string {
  const abs = resolve(target);
  if (existsSync(abs)) {
    try {
      return realpathSync(abs);
    } catch {
      return abs;
    }
  }
  const tail: string[] = [];
  let cursor = abs;
  const rootDir = parse(abs).root;
  while (cursor !== rootDir && !existsSync(cursor)) {
    tail.unshift(basename(cursor));
    const up = dirname(cursor);
    if (up === cursor) break;
    cursor = up;
  }
  let base = cursor;
  try {
    base = realpathSync(cursor);
  } catch {
    base = cursor;
  }
  return resolve(base, ...tail);
}

/**
 * Resolves `candidate` inside `root` and verifies both lexical and canonical (`realpathSync`)
 * containment. Throws when `candidate` escapes `root` directly or through a symlink.
 */
export function resolveWithinRoot(
  root: string,
  candidate: string,
  label = 'path'
): { abs: string; rel: string } {
  if (typeof candidate !== 'string' || !candidate.trim())
    throw new Error(`${label} must be a non-empty path`);
  if (candidate.includes('\0')) throw new Error(`${label} contains a NUL byte`);
  const rootAbs = resolve(root);
  const abs = resolve(rootAbs, candidate);
  if (!withinPath(abs, rootAbs))
    throw new Error(
      `${label} must stay inside root (escapes root): ${candidate}`
    );
  const realRoot = canonicalizeTarget(rootAbs);
  const realTarget = canonicalizeTarget(abs);
  if (!withinPath(realTarget, realRoot))
    throw new Error(
      `${label} must stay inside root (escapes root via symlink): ${candidate}`
    );
  const rel = relative(realRoot, realTarget).replaceAll('\\', '/');
  if (!rel || rel === '.' || rel.startsWith('../') || rel === '..') {
    if (realTarget !== realRoot)
      throw new Error(
        `${label} must stay inside root (escapes root): ${candidate}`
      );
  }
  return { abs: realTarget, rel };
}

/**
 * Strictly relative in-repo file path: rejects absolute inputs, `..`, symlinks escaping `root`,
 * and normalizes separators to `/`.
 */
export function safeContainedFile(
  root: string,
  candidate: string,
  label = 'file'
): { abs: string; rel: string } {
  const { abs, rel } = resolveWithinRoot(root, candidate, label);
  if (!rel || rel === '.')
    throw new Error(`${label} must name a file inside root: ${candidate}`);
  return { abs, rel };
}

/** Matches Octocode native's credential-file policy so secret files are never quoted into artifacts. */
export function isSensitiveCredentialPath(filePath: string): boolean {
  const norm = filePath.replaceAll('\\', '/');
  const parts = norm.split('/').filter(Boolean);
  for (const part of parts.slice(0, -1)) {
    if (CREDENTIAL_DIRS.has(part.toLowerCase())) return true;
  }
  const base = (parts.at(-1) ?? basename(norm)).toLowerCase();
  if (!base) return false;
  if (ALLOWED_DOTENV.has(base)) return false;
  if (base === '.env' || base.startsWith('.env.')) return true;
  if (CREDENTIAL_FILENAMES.has(base)) return true;
  if (
    base.startsWith('id_rsa') ||
    base.startsWith('id_ed25519') ||
    base.startsWith('id_ecdsa') ||
    base.startsWith('id_dsa')
  )
    return true;
  const dot = base.lastIndexOf('.');
  if (dot > 0 && CREDENTIAL_EXTENSIONS.has(base.slice(dot))) return true;
  return false;
}

/** Refuses sensitive OS/credential roots and honors explicit ALLOWED_PATHS when configured. */
export function assertAllowedHostPath(
  targetPath: string,
  label = 'path'
): string {
  if (typeof targetPath !== 'string' || !targetPath.trim())
    throw new Error(`${label} is required`);
  if (targetPath.includes('\0'))
    throw new Error(`${label} contains a NUL byte`);
  const real = canonicalizeTarget(targetPath);
  const systemBlocked = ['/etc', '/private/etc', '/proc', '/sys', '/dev'];
  for (const sys of systemBlocked) {
    if (withinPath(real, sys))
      throw new Error(
        `${label} is outside allowed workspace paths: ${targetPath}`
      );
  }
  let home = '';
  try {
    home = canonicalizeTarget(homedir());
  } catch {
    home = '';
  }
  if (home) {
    for (const dir of CREDENTIAL_DIRS) {
      if (withinPath(real, resolve(home, dir)))
        throw new Error(
          `${label} points into a credential directory: ${targetPath}`
        );
    }
  }
  const rawAllowed = process.env.ALLOWED_PATHS?.trim();
  if (rawAllowed) {
    const roots = rawAllowed
      .split(',')
      .map(s => s.trim())
      .filter(Boolean)
      .map(canonicalizeTarget);
    const ws = process.env.WORKSPACE_ROOT?.trim();
    if (ws) roots.push(canonicalizeTarget(ws));
    if (roots.length > 0 && !roots.some(r => withinPath(real, r))) {
      throw new Error(`${label} is outside ALLOWED_PATHS: ${targetPath}`);
    }
  }
  return real;
}
