import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const directory = mkdtempSync(join(tmpdir(), 'chrome-cookie-receipt-'));
const outfile = join(directory, 'bridge.mjs');
await build({
  entryPoints: [
    new URL('../../src/engine/cookie-bridge.mts', import.meta.url).pathname,
  ],
  outfile,
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  plugins: [
    {
      name: 'cookie-transport-fixture',
      setup(builder) {
        builder.onLoad({ filter: /[/\\]cdp-connection\.mts$/ }, () => ({
          contents: `import { readFileSync } from 'node:fs';
          export async function connectCDP() {
            return { close() {}, async send(method) {
              if (method === 'Storage.getCookies') return { cookies: JSON.parse(readFileSync(process.env.COOKIE_OBSERVED, 'utf8')) };
              if (method === 'Storage.setCookies') return {};
              throw Error('Unexpected method: ' + method);
            }};
          }`,
          loader: 'js',
        }));
        builder.onLoad({ filter: /[/\\]engine-io\.mts$/ }, () => ({
          contents: `export const OCTOCODE_DIR = '.octocode';
          export const PACKAGE_TMP = ['octocode-browser-tools', 'tmp'];
          export const cdpHttp = async () => ({webSocketDebuggerUrl: 'ws://fixture'});
          export const octocodeWorkspace = () => process.cwd();
          export const packageTmpDir = (dir = process.cwd()) => dir + '/octocode-browser-tools/tmp';`,
          loader: 'js',
        }));
      },
    },
  ],
});
test.after(() => rmSync(directory, { recursive: true, force: true }));

const cookie = {
  name: 'session',
  value: 'requested-private-value',
  domain: 'example.test',
  path: '/',
  secure: true,
  httpOnly: true,
  expires: -1,
};
function transfer(requested, observed) {
  const input = join(directory, 'input.json');
  const readback = join(directory, 'observed.json');
  writeFileSync(input, JSON.stringify({ cookies: [requested] }));
  writeFileSync(readback, JSON.stringify([observed]));
  return spawnSync(
    process.execPath,
    [
      outfile,
      '--i-understand-secrets',
      '--to-port',
      '9222',
      '--from-storage-state',
      input,
    ],
    {
      encoding: 'utf8',
      cwd: directory,
      env: { ...process.env, COOKIE_OBSERVED: readback },
    }
  );
}

test('a stale cookie with the same identity is not counted as transferred', () => {
  const result = transfer(cookie, {
    ...cookie,
    value: 'previous-private-value',
  });
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.match(result.stdout, /COOKIE_STATE_MISMATCH.*fields=value/);
  assert.match(result.stdout, /injected=0\/1/);
  assert.doesNotMatch(
    result.stdout + result.stderr,
    /requested-private-value|previous-private-value/
  );
});

test('readback verifies explicitly requested attributes without exposing values', () => {
  const requested = {
    ...cookie,
    sameSite: 'Strict',
    expires: 1900000000,
    priority: 'High',
    sourceScheme: 'Secure',
    sourcePort: 443,
  };
  const observed = {
    ...requested,
    secure: false,
    httpOnly: false,
    sameSite: 'Lax',
    expires: 1800000000,
    priority: 'Low',
    sourceScheme: 'NonSecure',
    sourcePort: 80,
  };
  const result = transfer(requested, observed);
  assert.equal(result.status, 1, result.stdout + result.stderr);
  for (const field of [
    'secure',
    'httpOnly',
    'sameSite',
    'expires',
    'priority',
    'sourceScheme',
    'sourcePort',
  ])
    assert.match(result.stdout, new RegExp(field));
  assert.doesNotMatch(result.stdout + result.stderr, /requested-private-value/);
});

test('session lifetime is verified, while unspecified attributes keep browser defaults', () => {
  const mismatch = transfer(cookie, {
    ...cookie,
    expires: 1900000000,
    session: false,
  });
  assert.equal(mismatch.status, 1, mismatch.stdout + mismatch.stderr);
  assert.match(mismatch.stdout, /COOKIE_STATE_MISMATCH.*expires/);
  const accepted = transfer(cookie, {
    ...cookie,
    session: true,
    sameSite: 'Lax',
    priority: 'Medium',
    sourceScheme: 'Secure',
    sourcePort: 443,
  });
  assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
  assert.match(accepted.stdout, /injected=1\/1/);
  assert.doesNotMatch(accepted.stdout, /COOKIE_STATE_MISMATCH/);
});
