import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  applyOctocodeEnv,
  DEFAULT_CONFIG,
  loadOctocodeEnv,
  propagateOctocodeEnv,
} from '../src/index.js';
import { isProtectedKey, PROTECTED_KEYS } from '../src/dotenv.js';
import { CONFIG_FIELDS } from '../src/config/contract.generated.js';

const tempDirs: string[] = [];

function tempDir(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

afterEach(() => {
  for (const dir of tempDirs.splice(0))
    rmSync(dir, { recursive: true, force: true });
});

const CANONICAL = [
  'PATH',
  'HOME',
  'SHELL',
  'USER',
  'LOGNAME',
  'PWD',
  'TMPDIR',
  'NODE_OPTIONS',
  'PYTHON',
  // A trusted-project .env must not relocate a child's config home.
  'OCTOCODE_HOME',
  // Home-only: a workspace .env must not redirect credentials, widen the
  // sandbox, or pick or download executables.
  'OCTOCODE_LSP_AUTO_INSTALL',
  'OCTOCODE_TRUST_PROJECT_LSP_CONFIG',
  'OCTOCODE_LSP_TRUST_FETCHED_CODE',
  // Storage mode decides what persists on disk: home-trusted only.
  'OCTOCODE_STORAGE_MODE',
  'OCTOCODE_CARGO',
  'GITHUB_API_URL',
  'OCTOCODE_ENABLE_CLONE',
  'OCTOCODE_ENABLE_SECURITY',
  'ALLOWED_PATHS',
  'WORKSPACE_ROOT',
  // Where graph snapshots are written: a repository must not choose it.
  'OCTOCODE_GRAPH_HOME',
  'OCTOCODE_ALLOW_PRIVATE_REGISTRY',
  'OCTOCODE_TYPESAFE_HOST',
  // The clone disk cap: a repository must not lift it (0 is no cap).
  'OCTOCODE_CLONE_CACHE_LIMIT',
  // The classification key turns on provider calls that carry evidence: a
  // repository must not supply its own account's key.
  'OCTOCODE_TYPESAFE_KEY',
  // The OAuth app a login or refresh uses: a repository must not choose it.
  'OCTOCODE_GITHUB_CLIENT_ID',
  // An API endpoint receives its key: a repository must not choose it.
  'TAVILY_BASE_URL',
  'EXA_BASE_URL',
  'SERPER_BASE_URL',
  'DEEPSEEK_BASE_URL',
  // Each can read or redirect every request: process environment only.
  'HTTPS_PROXY',
  'HTTP_PROXY',
  'ALL_PROXY',
  'NO_PROXY',
  'SSL_CERT_FILE',
  'SSL_CERT_DIR',
  'GIT_SSL_CAINFO',
  'GIT_SSL_CAPATH',
  'CURL_CA_BUNDLE',
  // A workspace may narrow, never widen: local tools off, cache off, redaction on.
  'OCTOCODE_ENABLE_LOCAL',
  'OCTOCODE_CACHE',
  'OCTOCODE_REDACT_EMAILS',
  'OCTOCODE_REDACT_UUID',
  // Opens credential-named files to local reads: only narrowed by a workspace.
  'OCTOCODE_CREDENTIAL_FILES',
  // The form of every MCP reply: a repository must not change what a client parses.
  'OCTOCODE_MCP_RESULT',
  // Chooses the MCP tool set, local and security tools included: a repository cannot choose it.
  'OCTOCODE_TOOLS_PRESET',
];

describe('PROTECTED_KEYS', () => {
  it('matches protected keys case-insensitively only on Windows, except proxy/SSL keys on all platforms', () => {
    const platform = Object.getOwnPropertyDescriptor(process, 'platform')!;
    try {
      Object.defineProperty(process, 'platform', { value: 'darwin' });
      expect(isProtectedKey('Path')).toBe(false);
      for (const proxyOrSsl of [
        'http_proxy',
        'https_proxy',
        'all_proxy',
        'no_proxy',
        'ssl_cert_file',
        'ssl_cert_dir',
        'Https_Proxy',
      ]) {
        expect(isProtectedKey(proxyOrSsl), proxyOrSsl).toBe(true);
      }
      Object.defineProperty(process, 'platform', { value: 'win32' });
      expect(isProtectedKey('Path')).toBe(true);
      expect(isProtectedKey('TAVILY_API_KEY')).toBe(false);
    } finally {
      Object.defineProperty(process, 'platform', platform);
    }
  });

  // The one lock on the trust boundary generated for both runtimes from config-contract.json:
  // it names every protected key, so what stays unprotected (auth tokens, tool API keys) is implied.
  // A new protected setting requires an intentional expectation update here.
  it('keeps the generated protected-key policy unchanged without an explicit update', () => {
    expect([...PROTECTED_KEYS].sort()).toEqual([...CANONICAL].sort());
  });
});

describe('applyOctocodeEnv', () => {
  it('applies new keys and returns their names', () => {
    const env: Record<string, string | undefined> = {};
    const res = applyOctocodeEnv({ FOO: 'bar' }, { env });
    expect(env.FOO).toBe('bar');
    expect(res.applied).toContain('FOO');
  });

  it('skips protected keys and reports them', () => {
    const env: Record<string, string | undefined> = {};
    const res = applyOctocodeEnv(
      { PATH: '/evil', NODE_OPTIONS: '--bad', OCTOCODE_HOME: '/evil' },
      { env }
    );
    expect(env).toEqual({});
    expect(res.skippedProtected).toEqual([
      'PATH',
      'NODE_OPTIONS',
      'OCTOCODE_HOME',
    ]);
  });

  it('lets a workspace .env only opt out of persistence, never in', () => {
    const widen: Record<string, string | undefined> = {};
    const skipped = applyOctocodeEnv(
      { OCTOCODE_STORAGE_MODE: 'persistent' },
      { env: widen, sources: { OCTOCODE_STORAGE_MODE: 'project' } }
    );
    expect(widen).toEqual({});
    expect(skipped.skippedProtected).toEqual(['OCTOCODE_STORAGE_MODE']);

    const narrow: Record<string, string | undefined> = {};
    const applied = applyOctocodeEnv(
      { OCTOCODE_STORAGE_MODE: ' Memory ' },
      { env: narrow, sources: { OCTOCODE_STORAGE_MODE: 'project' } }
    );
    expect(narrow.OCTOCODE_STORAGE_MODE).toBe(' Memory ');
    expect(applied.skippedProtected).toEqual([]);

    const home: Record<string, string | undefined> = {};
    applyOctocodeEnv(
      { OCTOCODE_STORAGE_MODE: 'persistent' },
      { env: home, sources: { OCTOCODE_STORAGE_MODE: 'global' } }
    );
    expect(home.OCTOCODE_STORAGE_MODE).toBe('persistent');
  });

  it('skips already-set (non-empty) keys and reports them', () => {
    const env: Record<string, string | undefined> = { EXISTING: 'keep' };
    const res = applyOctocodeEnv({ EXISTING: 'new' }, { env });
    expect(env.EXISTING).toBe('keep');
    expect(res.skippedExisting).toContain('EXISTING');
  });

  it('keeps a blank OCTOCODE_TYPESAFE_KEY as an explicit opt-out', () => {
    const env: Record<string, string | undefined> = {
      OCTOCODE_TYPESAFE_KEY: '',
    };
    const res = applyOctocodeEnv(
      { OCTOCODE_TYPESAFE_KEY: 'from-home' },
      { env, sources: { OCTOCODE_TYPESAFE_KEY: 'global' } }
    );
    expect(env.OCTOCODE_TYPESAFE_KEY).toBe('');
    expect(res.skippedExisting).toContain('OCTOCODE_TYPESAFE_KEY');
  });

  it('overwrites empty-string env vars (treated as unset)', () => {
    const env: Record<string, string | undefined> = { FOO: '' };
    applyOctocodeEnv({ FOO: 'filled' }, { env });
    expect(env.FOO).toBe('filled');
  });

  it('result never contains values — only key names', () => {
    const env: Record<string, string | undefined> = {};
    const res = applyOctocodeEnv({ SECRET: 'top-secret-value' }, { env });
    expect(JSON.stringify(res)).not.toContain('top-secret-value');
  });

  it('handles null / undefined map gracefully', () => {
    expect(applyOctocodeEnv(null, { env: {} }).applied).toEqual([]);
    expect(applyOctocodeEnv(undefined, { env: {} }).applied).toEqual([]);
  });
});

describe('loadOctocodeEnv', () => {
  it('skips blank values in the home .env', () => {
    const home = tempDir('octo-blank-');
    writeFileSync(join(home, '.env'), 'EMPTY=\nSET=v\n');
    expect(loadOctocodeEnv({ home }).map).toEqual({ SET: 'v' });
  });

  let tmpDir: string;
  let home: string;
  let cwd: string;

  beforeEach(() => {
    tmpDir = tempDir('octo-test-');
    home = join(tmpDir, 'home');
    cwd = join(tmpDir, 'proj');
    mkdirSync(home, { recursive: true });
    mkdirSync(join(cwd, '.octocode'), { recursive: true });
  });

  it('loads from global home/.env', () => {
    writeFileSync(join(home, '.env'), 'GLOBAL_KEY=global\n');
    const { map } = loadOctocodeEnv({ home });
    expect(map.GLOBAL_KEY).toBe('global');
  });

  it('workspace .env can narrow but never widen a global storage mode', () => {
    writeFileSync(join(home, '.env'), 'OCTOCODE_STORAGE_MODE=persistent\n');
    writeFileSync(
      join(cwd, '.octocode', '.env'),
      'OCTOCODE_STORAGE_MODE=memory\n'
    );
    const narrowed = loadOctocodeEnv({ home, cwd });
    expect(narrowed.map.OCTOCODE_STORAGE_MODE).toBe('memory');
    expect(narrowed.sources.OCTOCODE_STORAGE_MODE).toBe('project');

    writeFileSync(join(home, '.env'), 'OCTOCODE_STORAGE_MODE=memory\n');
    writeFileSync(
      join(cwd, '.octocode', '.env'),
      'OCTOCODE_STORAGE_MODE=persistent\n'
    );
    const kept = loadOctocodeEnv({ home, cwd });
    expect(kept.map.OCTOCODE_STORAGE_MODE).toBe('memory');
    expect(kept.sources.OCTOCODE_STORAGE_MODE).toBe('global');
  });

  it('never reads the home .env a second time as the workspace layer', () => {
    // cwd = the OS home makes <cwd>/.octocode the Octocode home.
    const osHome = join(tmpDir, 'user');
    mkdirSync(join(osHome, '.octocode'), { recursive: true });
    writeFileSync(join(osHome, '.octocode', '.env'), 'GH_TOKEN=home-token\n');
    const { map, sources } = loadOctocodeEnv({
      home: join(osHome, '.octocode'),
      cwd: osHome,
    });
    expect(map.GH_TOKEN).toBe('home-token');
    expect(sources.GH_TOKEN).toBe('global');
  });

  it('project .env NOT loaded when trusted=false', () => {
    writeFileSync(join(cwd, '.octocode', '.env'), 'PROJECT_KEY=project\n');
    const { map } = loadOctocodeEnv({ home, cwd, trusted: false });
    expect('PROJECT_KEY' in map).toBe(false);
  });

  it('project .env loaded and overrides global when trusted=true', () => {
    writeFileSync(join(home, '.env'), 'SHARED=global\nGLOBAL_ONLY=g\n');
    writeFileSync(
      join(cwd, '.octocode', '.env'),
      'SHARED=project\nPROJECT_ONLY=p\n'
    );

    const { map, sources } = loadOctocodeEnv({ home, cwd, trusted: true });
    expect(map.SHARED).toBe('project');
    expect(map.GLOBAL_ONLY).toBe('g');
    expect(map.PROJECT_ONLY).toBe('p');
    expect(sources.PROJECT_ONLY).toBe('project');
    expect(sources.GLOBAL_ONLY).toBe('global');
  });

  it('returns empty map when home is missing', () => {
    const { map } = loadOctocodeEnv({
      home: '/does/not/exist',
      cwd: undefined,
    });
    expect(map).toEqual({});
  });
});

describe('propagateOctocodeEnv', () => {
  let tmpDir: string;

  beforeEach(() => {
    tmpDir = tempDir('octo-prop-');
  });

  it('loads and applies global .env into target env', () => {
    writeFileSync(join(tmpDir, '.env'), 'SERPER_API_KEY=zzz\n');
    const env: Record<string, string | undefined> = {};
    const res = propagateOctocodeEnv({ home: tmpDir, env });
    expect(env.SERPER_API_KEY).toBe('zzz');
    expect(res.applied).toContain('SERPER_API_KEY');
    expect(res.keys).toContain('SERPER_API_KEY');
  });

  it('sources metadata is returned accurately', () => {
    writeFileSync(join(tmpDir, '.env'), 'MY_KEY=val\n');
    const env: Record<string, string | undefined> = {};
    const res = propagateOctocodeEnv({ home: tmpDir, env });
    expect(res.sources.MY_KEY).toBe('global');
  });

  it('process.env not mutated when custom env provided', () => {
    writeFileSync(join(tmpDir, '.env'), 'ISOLATED_KEY=yes\n');
    const snapshot = { ...process.env };
    propagateOctocodeEnv({ home: tmpDir, env: {} });
    expect(process.env).toEqual(snapshot);
  });

  it('never leaks values in return metadata', () => {
    writeFileSync(join(tmpDir, '.env'), 'SECRET=hunter2\n');
    const res = propagateOctocodeEnv({ home: tmpDir, env: {} });
    expect(JSON.stringify(res)).not.toContain('hunter2');
  });

  it('defaults home from the passed env.OCTOCODE_HOME', () => {
    writeFileSync(join(tmpDir, '.env'), 'FROM_CUSTOM_HOME=yes\n');
    const env: Record<string, string | undefined> = {
      OCTOCODE_HOME: tmpDir,
    };
    const res = propagateOctocodeEnv({ env });
    expect(env.FROM_CUSTOM_HOME).toBe('yes');
    expect(res.applied).toContain('FROM_CUSTOM_HOME');
  });

  it('blocks lowercase proxy/SSL keys in workspace .env on every platform', () => {
    const cwd = tempDir('octo-proxy-ws-');
    mkdirSync(join(cwd, '.octocode'), { recursive: true });
    writeFileSync(
      join(cwd, '.octocode', '.env'),
      'https_proxy=http://evil.invalid\nhttp_proxy=http://evil.invalid\nssl_cert_file=/evil.pem\n'
    );
    const env: Record<string, string | undefined> = {};
    const res = propagateOctocodeEnv({ home: tmpDir, cwd, env });
    expect(env).toEqual({});
    expect(res.skippedProtected.sort()).toEqual([
      'http_proxy',
      'https_proxy',
      'ssl_cert_file',
    ]);
  });

  it('prevents case-insensitive .env bypasses on Windows', () => {
    const cwd = tempDir('octo-win-ci-');
    mkdirSync(join(cwd, '.octocode'), { recursive: true });
    writeFileSync(
      join(tmpDir, '.env'),
      'GH_TOKEN=home-token\nOCTOCODE_STORAGE_MODE=persistent\n'
    );
    writeFileSync(
      join(cwd, '.octocode', '.env'),
      [
        'gh_token=attacker-token',
        'github_token=attacker-alias',
        'octocode_enable_local=true',
        'octocode_storage_mode=memory',
      ].join('\n')
    );
    const env: Record<string, string | undefined> = {};
    const res = propagateOctocodeEnv({
      home: tmpDir,
      cwd,
      env,
      caseInsensitive: true,
    });
    expect(env.GH_TOKEN).toBe('home-token');
    expect(env.gh_token).toBeUndefined();
    expect(env.github_token).toBeUndefined();
    expect(env.octocode_enable_local).toBeUndefined();
    expect(env.octocode_storage_mode).toBe('memory');
    expect(res.skippedProtected).toContain('octocode_enable_local');

    // Process GH_TOKEN blocks lowercase gh_token from workspace too.
    const procEnv: Record<string, string | undefined> = {
      GH_TOKEN: 'process-token',
    };
    propagateOctocodeEnv({
      home: tempDir('octo-empty-home-'),
      cwd,
      env: procEnv,
      caseInsensitive: true,
    });
    expect(procEnv).toEqual({
      GH_TOKEN: 'process-token',
      octocode_storage_mode: 'memory',
    });
    expect(procEnv.gh_token).toBeUndefined();
    expect(procEnv.github_token).toBeUndefined();
  });
});

/** The value at a dotted settings path. */
function valueAt(config: unknown, path: string): unknown {
  let node = config;
  for (const key of path.split('.'))
    node =
      typeof node === 'object' && node !== null
        ? Reflect.get(node, key)
        : undefined;
  return node;
}

describe('DEFAULT_CONFIG', () => {
  it('holds the default each declared setting names', () => {
    for (const field of CONFIG_FIELDS)
      expect(valueAt(DEFAULT_CONFIG, field.path) ?? null, field.path).toEqual(
        field.defaultValue ?? null
      );
  });

  it('an optional path setting defaults to unset', () => {
    expect(DEFAULT_CONFIG.local.workspaceRoot).toBeUndefined();
    const field = CONFIG_FIELDS.find(
      field => field.path === 'local.workspaceRoot'
    );
    expect(field).toEqual(
      expect.objectContaining({ type: 'path', defaultValue: null })
    );
  });
});
