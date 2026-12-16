// `.env` loading and propagation with the shared dotenv policy (the native
// resolver applies the same rules): parse, merge home then workspace, and
// apply into an environment without overriding what it already sets. A
// workspace value wins per key, except for API keys (`API_KEYS`), where the
// home value stands and a workspace only fills a key the home file lacks.

import fs from 'node:fs';
import path from 'node:path';
import {
  API_KEYS,
  CONFIG_FIELDS,
  ENV_TOKEN_VARS,
  HOME_TRUSTED_ENV_KEYS,
  PROTECTED_KEY_NAMES,
  WORKSPACE_NARROW_ONLY_ENV,
} from './config/contract.generated.js';
import { getOctocodeHome } from './home.js';

/** API keys: the home `.env` value beats a workspace one (process > home > workspace). */
const API_KEY_NAMES: ReadonlySet<string> = new Set(
  API_KEYS.map(key => key.name)
);
const API_KEY_NAMES_CI: ReadonlySet<string> = new Set(
  API_KEYS.map(key => key.name.toUpperCase())
);

/** Keys restricted by the shared dotenv policy (infrastructure and security controls). */
export const PROTECTED_KEYS: ReadonlySet<string> = new Set(PROTECTED_KEY_NAMES);

/** Upper-cased protected keys for case-insensitive matching on Windows. */
const PROTECTED_KEYS_CI: ReadonlySet<string> = new Set(
  PROTECTED_KEY_NAMES.map(name => name.toUpperCase())
);

/**
 * Proxy and SSL environment variables (`dotenv: 'never'`) are read case-insensitively
 * by curl/libgit2/Node/Rust HTTP clients on every platform, so block all casings
 * unconditionally on every OS.
 */
const ALWAYS_CI_PROTECTED_KEYS: ReadonlySet<string> = new Set([
  'HTTP_PROXY',
  'HTTPS_PROXY',
  'ALL_PROXY',
  'NO_PROXY',
  'SSL_CERT_FILE',
  'SSL_CERT_DIR',
]);

const HOME_TRUSTED_ENV_KEY_SET: ReadonlySet<string> = new Set(
  HOME_TRUSTED_ENV_KEYS
);
const HOME_TRUSTED_ENV_KEY_SET_CI: ReadonlySet<string> = new Set(
  HOME_TRUSTED_ENV_KEYS.map(name => name.toUpperCase())
);

const WORKSPACE_NARROW_ONLY_ENV_CI: Readonly<Record<string, string>> =
  Object.fromEntries(
    Object.entries(WORKSPACE_NARROW_ONLY_ENV).map(([k, v]) => [
      k.toUpperCase(),
      v,
    ])
  );

function isApiKey(key: string, caseInsensitive: boolean): boolean {
  return caseInsensitive
    ? API_KEY_NAMES_CI.has(key.toUpperCase())
    : API_KEY_NAMES.has(key);
}

function isHomeTrustedKey(key: string, caseInsensitive: boolean): boolean {
  return caseInsensitive
    ? HOME_TRUSTED_ENV_KEY_SET_CI.has(key.toUpperCase())
    : HOME_TRUSTED_ENV_KEY_SET.has(key);
}

/**
 * Windows environment variables are case-insensitive, so a `.env` line like
 * `Path=…` would dodge an exact-case protected check and then fold into
 * `PATH`. Match case-insensitively on win32; POSIX keeps exact-case semantics
 * except for proxy/SSL keys which clients read case-insensitively everywhere.
 */
export function isProtectedKey(
  key: string,
  caseInsensitive = process.platform === 'win32'
): boolean {
  if (PROTECTED_KEYS.has(key)) return true;
  const upper = key.toUpperCase();
  if (ALWAYS_CI_PROTECTED_KEYS.has(upper)) return true;
  return caseInsensitive && PROTECTED_KEYS_CI.has(upper);
}

/**
 * Parse dotenv text into a { KEY: VALUE } map. Strict KEY=VALUE, `#` comments,
 * optional `export ` prefix, matching surrounding quotes stripped. No shell expansion.
 */
export function parseEnv(
  text: string | null | undefined
): Record<string, string> {
  const out: Record<string, string> = {};
  if (!text) return out;
  const cleaned = text.startsWith('\uFEFF') ? text.slice(1) : text;
  for (const rawLine of cleaned.split('\n')) {
    const trimmed = rawLine.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const normalized = trimmed.startsWith('export ')
      ? trimmed.slice('export '.length).trim()
      : trimmed;
    const eq = normalized.indexOf('=');
    if (eq === -1) continue;
    const key = normalized.slice(0, eq).trim();
    if (!key) continue;
    let value = normalized.slice(eq + 1).trim();
    if (
      value.length >= 2 &&
      ((value.startsWith('"') && value.endsWith('"')) ||
        (value.startsWith("'") && value.endsWith("'")))
    ) {
      value = value.slice(1, -1);
    }
    out[key] = value;
  }
  return out;
}

export function sameFile(left: string, right: string): boolean {
  if (path.resolve(left) === path.resolve(right)) return true;
  try {
    return fs.realpathSync(left) === fs.realpathSync(right);
  } catch {
    return false;
  }
}

function readTextIfExists(filePath: string): string {
  try {
    return fs.readFileSync(filePath, 'utf8');
  } catch {
    return '';
  }
}

/** One `.env` file's nonblank entries. */
export function fileEnv(filePath: string): Record<string, string> {
  const entries = Object.entries(parseEnv(readTextIfExists(filePath))).filter(
    ([, v]) => v.trim()
  );
  return Object.fromEntries(entries);
}

export interface LoadOctocodeEnvOptions {
  home?: string;
  cwd?: string;
  trusted?: boolean;
  caseInsensitive?: boolean;
}

export interface LoadOctocodeEnvResult {
  map: Record<string, string>;
  sources: Record<string, 'global' | 'project'>;
}

/**
 * Load merged Octocode env from global then project: project wins, except an
 * API key the global file sets, which stays global.
 * Returns { map, sources } where sources[key] = 'global' | 'project' (names only, no values).
 * The workspace file is loaded by default; hosts can explicitly opt out with trusted:false.
 */
export function loadOctocodeEnv({
  home,
  cwd,
  trusted = true,
  caseInsensitive = process.platform === 'win32',
}: LoadOctocodeEnvOptions = {}): LoadOctocodeEnvResult {
  const map: Record<string, string> = {};
  const sources: Record<string, 'global' | 'project'> = {};
  const keyByNorm = new Map<string, string>();
  const norm = (k: string): string => (caseInsensitive ? k.toUpperCase() : k);

  if (home) {
    for (const [k, v] of Object.entries(fileEnv(path.join(home, '.env')))) {
      const nk = norm(k);
      const prev = keyByNorm.get(nk);
      if (prev !== undefined && prev !== k) {
        delete map[prev];
        delete sources[prev];
      }
      map[k] = v;
      sources[k] = 'global';
      keyByNorm.set(nk, k);
    }
  }
  const workspaceEnv = cwd ? path.join(cwd, '.octocode', '.env') : undefined;
  // When cwd is the OS home, <cwd>/.octocode is the Octocode home: its .env is
  // the home layer only, never read a second time as the workspace layer.
  if (
    workspaceEnv &&
    trusted &&
    !(home && sameFile(workspaceEnv, path.join(home, '.env')))
  ) {
    for (const [k, v] of Object.entries(fileEnv(workspaceEnv))) {
      const nk = norm(k);
      const existing = keyByNorm.get(nk);
      // A workspace value for a protected key is dropped later; it must not
      // also evict the trusted home value for that key.
      if (
        existing !== undefined &&
        isProtectedKey(k, caseInsensitive) &&
        !workspaceMayNarrow(k, v, caseInsensitive)
      )
        continue;
      // A repository only fills an API key the user has not set globally.
      if (existing !== undefined && isApiKey(k, caseInsensitive)) continue;
      if (existing !== undefined && existing !== k) {
        delete map[existing];
        delete sources[existing];
      }
      map[k] = v;
      sources[k] = 'project';
      keyByNorm.set(nk, k);
    }
  }
  return { map, sources };
}

export interface ApplyOctocodeEnvOptions {
  env?: Record<string, string | undefined>;
  sources?: Record<string, 'global' | 'project'>;
  caseInsensitive?: boolean;
}

/**
 * The classification credential's variable (from the config contract):
 * present-but-blank in the process env, it disables every classification
 * feature and no file may refill it.
 */
export const CLASSIFICATION_KILL_SWITCH = CONFIG_FIELDS.find(
  field => field.path === 'classification.api'
)?.env?.name;

const CLASSIFICATION_KILL_SWITCH_CI = CLASSIFICATION_KILL_SWITCH?.toUpperCase();

/**
 * Home-trusted switches a workspace `.env` may set only to their narrowing
 * value (generated from the config contract, shared with the native resolver).
 */
function workspaceMayNarrow(
  key: string,
  value: string,
  caseInsensitive = process.platform === 'win32'
): boolean {
  const expected = caseInsensitive
    ? WORKSPACE_NARROW_ONLY_ENV_CI[key.toUpperCase()]
    : WORKSPACE_NARROW_ONLY_ENV[key];
  return expected === value.trim().toLowerCase();
}

/** The GitHub token variables, in the order they are read. */
const TOKEN_NAMES: readonly string[] = ENV_TOKEN_VARS;
const TOKEN_NAME_SET: ReadonlySet<string> = new Set(TOKEN_NAMES);
const TOKEN_NAME_SET_CI: ReadonlySet<string> = new Set(
  TOKEN_NAMES.map(name => name.toUpperCase())
);

function isTokenName(key: string, caseInsensitive: boolean): boolean {
  return caseInsensitive
    ? TOKEN_NAME_SET_CI.has(key.toUpperCase())
    : TOKEN_NAME_SET.has(key);
}

export interface ApplyOctocodeEnvResult {
  applied: string[];
  skippedProtected: string[];
  skippedExisting: string[];
}

/**
 * Apply a parsed env map into `env`. Skips keys already set (env wins over files) and
 * protected keys. Returns names only — never values — for logging/status.
 */
export function applyOctocodeEnv(
  map: Record<string, string> | null | undefined,
  {
    env = process.env,
    sources = {},
    caseInsensitive = process.platform === 'win32',
  }: ApplyOctocodeEnvOptions = {}
): ApplyOctocodeEnvResult {
  const applied: string[] = [];
  const skippedProtected: string[] = [];
  const skippedExisting: string[] = [];

  // What the environment set before any file.
  const before: Readonly<Record<string, string | undefined>> = { ...env };
  const beforeByNorm = new Map<
    string,
    { defined: boolean; nonBlank: boolean }
  >();
  if (caseInsensitive) {
    for (const [bk, bv] of Object.entries(before)) {
      if (bv === undefined) continue;
      const nk = bk.toUpperCase();
      const prev = beforeByNorm.get(nk);
      beforeByNorm.set(nk, {
        defined: true,
        nonBlank: Boolean(prev?.nonBlank || bv.trim()),
      });
    }
  }
  const beforeState = (
    key: string
  ): { defined: boolean; nonBlank: boolean } => {
    if (caseInsensitive) {
      return (
        beforeByNorm.get(key.toUpperCase()) ?? {
          defined: false,
          nonBlank: false,
        }
      );
    }
    const existing = before[key];
    return {
      defined: existing !== undefined,
      nonBlank: Boolean(existing?.trim()),
    };
  };

  // Resolve source precedence before token-name priority. Otherwise a
  // workspace `GH_TOKEN` could outrank a process or home `GITHUB_TOKEN`.
  const processSelected = Object.entries(before).some(
    ([bk, bv]) => isTokenName(bk, caseInsensitive) && Boolean(bv?.trim())
  );
  // Tokens are API keys: a home token shadows every workspace token.
  const homeSelected = Object.entries(map ?? {}).some(
    ([mk, mv]) =>
      sources[mk] === 'global' &&
      isTokenName(mk, caseInsensitive) &&
      Boolean(mv?.trim())
  );

  for (const [key, value] of Object.entries(map ?? {})) {
    const trustedHomeKey =
      sources[key] === 'global' && isHomeTrustedKey(key, caseInsensitive);
    const narrowsPersistence =
      sources[key] === 'project' &&
      workspaceMayNarrow(key, value, caseInsensitive);
    if (
      isProtectedKey(key, caseInsensitive) &&
      !trustedHomeKey &&
      !narrowsPersistence
    ) {
      skippedProtected.push(key);
      continue;
    }
    const existing = beforeState(key);
    const shadowed =
      isTokenName(key, caseInsensitive) &&
      (processSelected || (homeSelected && sources[key] === 'project'));
    const isKillSwitch =
      CLASSIFICATION_KILL_SWITCH !== undefined &&
      (caseInsensitive
        ? key.toUpperCase() === CLASSIFICATION_KILL_SWITCH_CI
        : key === CLASSIFICATION_KILL_SWITCH);
    // A present-but-blank classification key is an explicit opt-out.
    if (existing.nonBlank || shadowed || (isKillSwitch && existing.defined)) {
      skippedExisting.push(key);
      continue;
    }
    env[key] = value;
    applied.push(key);
  }
  return { applied, skippedProtected, skippedExisting };
}

export interface PropagateOctocodeEnvOptions {
  home?: string;
  cwd?: string;
  trusted?: boolean;
  env?: Record<string, string | undefined>;
  caseInsensitive?: boolean;
}

export interface PropagateOctocodeEnvResult extends ApplyOctocodeEnvResult {
  sources: Record<string, 'global' | 'project'>;
  keys: string[];
}

/** Convenience: load + apply in one call. Returns names-only metadata. */
export function propagateOctocodeEnv({
  env = process.env,
  home = getOctocodeHome(env),
  cwd,
  trusted = true,
  caseInsensitive,
}: PropagateOctocodeEnvOptions = {}): PropagateOctocodeEnvResult {
  const { map, sources } = loadOctocodeEnv({
    home,
    cwd,
    trusted,
    caseInsensitive,
  });
  const result = applyOctocodeEnv(map, { env, sources, caseInsensitive });
  return { ...result, sources, keys: Object.keys(map) };
}
