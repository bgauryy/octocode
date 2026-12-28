// The declaration is the one place Octocode configuration is known: what exists,
// its type, its default, whether it is sensitive, and whether a workspace may set it.
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { contractFromDeclaration } from '../scripts/config-contract/declaration/index.ts';
import {
  flattenFields,
  orderedEnvironment,
} from '../scripts/config-contract/model.ts';

const ROOT = fileURLToPath(new URL('../../..', import.meta.url));
const contract = contractFromDeclaration();
const fields = flattenFields(contract);
const declared = new Set([
  ...Object.keys(contract.environment),
  ...fields.flatMap(field => (field.env ? [field.env.name] : [])),
]);

// Names read outside the contract on purpose: development/test seams or private
// child-process values, never something a user configures.
const NOT_CONFIGURATION = new Map([
  [
    'OCTOCODE_NATIVE_BIN',
    'dev-only launcher override, gated by devOverridesAllowed',
  ],
  [
    'OCTOCODE_NET_GUARD_TEST_LOOPBACK',
    'lets skill tests reach a loopback server',
  ],
  ['OCTOCODE_CLI', 'skill scripts: which local CLI to run'],
  [
    'OCTOCODE_CODING_AGENT',
    'set by the Octocode Coding Agent shell alongside its own OCTOCODE_CLI bundle',
  ],
  [
    'OCTOCODE_GRAPH_STDIO',
    'test/debug seam for forcing or disabling the persistent octocode-mcp serve --stdio worker',
  ],
  [
    'OCTOCODE_GRAPH_STDIO_IDLE_MS',
    'test/debug seam for the persistent octocode-mcp serve --stdio worker idle shutdown timeout',
  ],
  [
    'OCTOCODE_GRAPH_CONTRACT_CACHE',
    'test/debug seam for enabling the pinned-cli schema contract disk cache under overridden binaries',
  ],
  [
    'OCTOCODE_GRAPH_TRACE',
    'benchmark-only process flag for graph startup timings on stderr',
  ],
  [
    'OCTOCODE_LSP_ROUTER',
    'rollout/rollback seam selecting adaptive vs legacy lspSearch routing',
  ],
  [
    'OCTOCODE_LANE',
    'the dev task runner names its lane with it; the graph cache leaves it out of its settings key',
  ],
  [
    'OCTOCODE_ASKPASS_USERNAME_PROMPT',
    'private Git helper prompt, set for one child by AskPass',
  ],
  [
    'OCTOCODE_ASKPASS_PASSWORD_PROMPT',
    'private Git helper prompt, set for one child by AskPass',
  ],
  [
    'OCTOCODE_ASKPASS_TOKEN',
    'private Git helper credential, set for one child by AskPass',
  ],
  ['SERVICE_API_KEY', 'the example in the is_secret_key doc comment'],
  [
    'OCTOCODE_BUILD_IDENTITY',
    'compile-time value build/identity.rs sets with cargo:rustc-env, never read at run time',
  ],
  [
    'OCTOCODE_BUILD_IDENTITY_ROOTS',
    'compile-time value build/identity.rs sets with cargo:rustc-env, never read at run time',
  ],
]);

function walk(directory: string, keep: (path: string) => boolean): string[] {
  return readdirSync(`${ROOT}/${directory}`, {
    recursive: true,
    encoding: 'utf8',
  })
    .map(path => `${directory}/${path}`)
    .filter(keep);
}

function sources(): string[] {
  // A skill's scripts/keys.mjs is this package, bundled: it carries the whole contract.
  const isTest =
    /tests?[./]|\/tests\/|\.test\.|\/scripts\/keys\.mjs$|node_modules|process_fixture\.rs$/;
  return [
    ...walk('packages/octocode-mcp/src', path => path.endsWith('.ts')),
    // The graph package's TypeScript runtime (CLI, saved-graph commands, channel) reads configuration too.
    ...walk(
      'packages/octocode-graph/src',
      path => path.endsWith('.ts') && !path.endsWith('.d.ts')
    ),
    ...walk('packages/octocode-native/crates', path =>
      /\/src\/.*\.rs$/.test(path)
    ),
    ...walk('skills', path => /\/scripts\/(lib\/)?[^/]+\.mjs$/.test(path)),
  ].filter(path => !isTest.test(path));
}

describe('the configuration contract is complete', () => {
  it('declares every Octocode variable, API key and API endpoint the code reads', () => {
    const pattern =
      /\b(OCTOCODE_[A-Z][A-Z0-9_]*|[A-Z][A-Z0-9_]*_API_KEY|[A-Z][A-Z0-9_]*_BASE_URL)\b/g;
    const found = new Map<string, string>();
    for (const path of sources()) {
      for (const [name] of readFileSync(`${ROOT}/${path}`, 'utf8').matchAll(
        pattern
      )) {
        if (!found.has(name)) found.set(name, path);
      }
    }
    const missing = [...found].filter(
      ([name]) => !declared.has(name) && !NOT_CONFIGURATION.has(name)
    );
    expect(missing).toEqual([]);
    const stale = [...NOT_CONFIGURATION.keys()].filter(
      name => !found.has(name)
    );
    expect(stale).toEqual([]);
  });

  it('never lets a workspace choose where a secret is sent', () => {
    const { homeTrusted } = orderedEnvironment(fields, contract);
    const endpoints = [...declared].filter(name =>
      /_(BASE_URL|API_URL|API_HOST)$/.test(name)
    );
    expect(endpoints.length).toBeGreaterThan(0);
    expect(endpoints.filter(name => !homeTrusted.includes(name))).toEqual([]);
  });

  it('marks every secret as sensitive, GitHub tokens included', () => {
    const { credentialNames } = orderedEnvironment(fields, contract);
    const secretNamed = [...declared].filter(name =>
      /(_API_KEY|_TOKEN|SCRAPING_ANT|_API)$/.test(name)
    );
    expect(secretNamed.length).toBeGreaterThan(0);
    expect(secretNamed.filter(name => !credentialNames.includes(name))).toEqual(
      []
    );
  });

  it('treats proxies and certificate stores as process-only, since they can intercept every call', () => {
    for (const name of [
      'HTTPS_PROXY',
      'HTTP_PROXY',
      'ALL_PROXY',
      'NO_PROXY',
      'SSL_CERT_FILE',
      'SSL_CERT_DIR',
      'GIT_SSL_CAINFO',
      'GIT_SSL_CAPATH',
      'CURL_CA_BUNDLE',
    ]) {
      expect(contract.environment[name]?.dotenv, name).toBe('never');
    }
  });

  it('states a type and a default for every entry a reader can look up', () => {
    // Protected or passed through to other programs, not configured.
    const system = new Set([
      'PATH',
      'HOME',
      'SHELL',
      'USER',
      'LOGNAME',
      'PWD',
      'TMPDIR',
      'NODE_OPTIONS',
      'PYTHON',
      'GIT_SSL_CAINFO',
      'GIT_SSL_CAPATH',
      'CURL_CA_BUNDLE',
      'OCTOCODE_CARGO',
    ]);
    const entries = Object.entries(contract.environment).filter(
      ([name]) => !system.has(name)
    );
    expect(
      entries.filter(([, entry]) => !entry.description).map(([name]) => name)
    ).toEqual([]);
    expect(
      entries.filter(([, entry]) => !entry.type).map(([name]) => name)
    ).toEqual([]);
    expect(
      entries.filter(([, entry]) => !entry.displayDefault).map(([name]) => name)
    ).toEqual([]);
  });

  it('groups every provider key and links where to get it when a site issues one', () => {
    const keys = Object.entries(contract.environment).filter(
      ([, entry]) => entry.credential
    );
    const provider = keys.filter(([name]) =>
      /_API_KEY$|^SCRAPING_ANT$/.test(name)
    );
    expect(provider.length).toBeGreaterThan(0);
    expect(
      provider.filter(([, entry]) => !entry.group).map(([name]) => name)
    ).toEqual([]);
    expect(
      provider.filter(([, entry]) => !entry.docsUrl).map(([name]) => name)
    ).toEqual([]);
  });
});

describe('what derives from the contract', () => {
  it('search.mjs defaults match the endpoints the contract documents', () => {
    const script = readFileSync(
      `${ROOT}/skills/common/scripts/search.mjs`,
      'utf8'
    );
    const endpoints = Object.entries(contract.environment)
      .filter(
        ([, entry]) => entry.group === 'Web search' && entry.type === 'url'
      )
      .map(([name]) => name);
    expect(endpoints.length).toBeGreaterThan(0);
    for (const name of endpoints) {
      expect(script).toContain(
        `getKey('${name}').value || '${contract.environment[name]?.displayDefault}'`
      );
    }
  });

  it('the settings page keeps no list of keys or providers of its own', () => {
    const assets = `${ROOT}/packages/octocode-native/crates/cli/src/cli/config_view/assets`;
    const page =
      readFileSync(`${assets}/app.js`, 'utf8') +
      readFileSync(`${assets}/core.js`, 'utf8');
    expect(page).not.toMatch(
      /TAVILY_API_KEY|EXA_API_KEY|SERPER_API_KEY|GH_TOKEN|https:\/\/[a-z.]+\.(ai|dev|com)/
    );
  });
});
