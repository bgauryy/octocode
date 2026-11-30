'use strict';

const assert = require('node:assert/strict');
const { after, test } = require('node:test');
const { createHash } = require('node:crypto');
const { execFileSync } = require('node:child_process');
const { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } = require('node:fs');
const nodePath = require('node:path');
const { tmpdir } = require('node:os');
const { extractTarFile, fetchNativeBinary, registryFor, reportsVersion, sameVersion } = require('../bin/fetch-binary.cjs');

const SUFFIX = 'linux-x64-gnu';
const VERSION = '1.2.3';
const BINARY = Buffer.from('#!/bin/sh\necho "octocode-mcp 1.2.3"\n');
const tempDirs = [];

function tempDir(prefix) {
  const dir = mkdtempSync(nodePath.join(tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

after(() => {
  for (const dir of tempDirs) rmSync(dir, { recursive: true, force: true });
});

/** A real npm-style tarball: `package/octocode-mcp` and `package/package.json`, gzipped. */
function tarball() {
  const root = tempDir('octocode-pack-');
  mkdirSync(nodePath.join(root, 'package'));
  writeFileSync(nodePath.join(root, 'package', 'package.json'), '{}');
  writeFileSync(nodePath.join(root, 'package', 'octocode-mcp'), BINARY, { mode: 0o755 });
  const archive = nodePath.join(root, 'pkg.tgz');
  execFileSync('tar', ['-czf', archive, '-C', root, 'package']);
  return readFileSync(archive);
}

function registry(bytes, { integrity } = {}) {
  const calls = [];
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  const fetch = async url => {
    calls.push(url);
    if (url.endsWith('.tgz')) return { ok: true, arrayBuffer: async () => bytes };
    return {
      ok: true,
      json: async () => ({ dist: { tarball: 'https://cdn.example/pkg.tgz', integrity: integrity ?? sha512 } }),
    };
  };
  return { calls, fetch };
}

const notFound = async () => ({ ok: false, status: 404 });

function tarHeader(name, size, type) {
  const header = Buffer.alloc(512);
  header.write(name, 0);
  header.write(size.toString(8).padStart(11, '0'), 124);
  header.write(type, 156);
  return header;
}

const pad = data => Buffer.concat([data, Buffer.alloc((512 - (data.length % 512)) % 512)]);

const options = (home, fetch, run = () => `octocode-mcp ${VERSION}\n`) => ({
  suffix: SUFFIX,
  version: VERSION,
  home,
  env: {},
  fetch,
  log: () => {},
  run,
});

test('a reported version is the pinned one, optionally with a hex fingerprint suffix', () => {
  assert.equal(reportsVersion('octocode-mcp 1.2.3\n', '1.2.3'), true);
  assert.equal(reportsVersion('octocode-mcp 1.2.3+01a553b7\n', '1.2.3'), true);
  assert.equal(reportsVersion('octocode-mcp 1.2.4+01a553b7', '1.2.3'), false);
  assert.equal(reportsVersion('octocode-mcp 1.2.3+zzz', '1.2.3'), false);
  assert.equal(reportsVersion('octocode-mcp 1.2.3+', '1.2.3'), false);
  assert.equal(reportsVersion('octocode-mcp 1.2.3-rc.1', '1.2.3'), false);
  assert.equal(reportsVersion('other 1.2.3', '1.2.3'), false);
  assert.equal(reportsVersion('octocode 1.2.3', '1.2.3'), false, 'the program name is octocode-mcp');
  assert.equal(sameVersion('1.2.3+0a1b', '1.2.3'), true);
  assert.equal(sameVersion('1.2.3+0A1B', '1.2.3'), false);
  assert.equal(sameVersion('9.9.9', '1.2.3'), false);
});

test('accepts a binary that reports the pinned version with its fingerprint', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball());
  const path = await fetchNativeBinary(options(home, fetch, () => `octocode-mcp ${VERSION}+01a553b7\n`));
  assert.ok(existsSync(path));
});

test('registryFor follows the scope registry, then the default registry, like npm', () => {
  const name = '@octocodeai/octocode-native-linux-x64-gnu';
  assert.equal(registryFor(name, {}), 'https://registry.npmjs.org/');
  assert.equal(registryFor(name, { npm_config_registry: 'https://mirror.example/npm' }), 'https://mirror.example/npm/');
  assert.equal(
    registryFor(name, {
      npm_config_registry: 'https://mirror.example/npm/',
      'npm_config_@octocodeai:registry': 'https://scoped.example/',
    }),
    'https://scoped.example/'
  );
});

test('downloads, verifies and caches the platform binary once', async () => {
  const home = tempDir('octocode-home-');
  const { calls, fetch } = registry(tarball());
  const path = await fetchNativeBinary(options(home, fetch));

  assert.equal(path, nodePath.join(home, 'native', VERSION, SUFFIX, 'octocode-mcp'));
  assert.deepEqual(readFileSync(path), BINARY);
  if (process.platform !== 'win32') assert.equal(statSync(path).mode & 0o111, 0o111);
  assert.deepEqual(calls, [
    'https://registry.npmjs.org/@octocodeai%2foctocode-native-linux-x64-gnu/1.2.3',
    'https://cdn.example/pkg.tgz',
  ]);
  assert.deepEqual(readdirSync(nodePath.join(home, 'native', VERSION, SUFFIX)), ['octocode-mcp']);

  assert.equal(await fetchNativeBinary(options(home, fetch)), path);
  assert.equal(calls.length, 2, 'the cached binary needs no network');
});

test('refuses a tarball whose sha512 does not match the registry', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball(), { integrity: `sha512-${Buffer.alloc(64).toString('base64')}` });
  await assert.rejects(fetchNativeBinary(options(home, fetch)), /integrity mismatch/);
  assert.equal(existsSync(nodePath.join(home, 'native', VERSION, SUFFIX, 'octocode-mcp')), false);
});

test('refuses a binary that reports another version and leaves no file behind', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball());
  await assert.rejects(
    fetchNativeBinary(options(home, fetch, () => 'octocode-mcp 9.9.9')),
    /reports 'octocode-mcp 9\.9\.9', expected 'octocode-mcp 1\.2\.3'/
  );
  assert.deepEqual(readdirSync(nodePath.join(home, 'native', VERSION, SUFFIX)), []);
});

test('names the HTTP failure', async () => {
  const home = tempDir('octocode-home-');
  await assert.rejects(fetchNativeBinary(options(home, notFound)), /answered HTTP 404/);
});

test('extractTarFile reads a pax long path and misses an absent file', () => {
  const long = `package/${'d/'.repeat(60)}octocode-mcp`;
  const record = ` path=${long}\n`;
  const pax = Buffer.from(`${record.length + String(record.length + 3).length}${record}`);
  const body = Buffer.from('binary');
  const tar = Buffer.concat([
    tarHeader('PaxHeader', pax.length, 'x'),
    pad(pax),
    tarHeader('truncated', body.length, '0'),
    pad(body),
    Buffer.alloc(1024),
  ]);
  assert.deepEqual(extractTarFile(tar, long), body);
  assert.equal(extractTarFile(tar, 'package/octocode-mcp'), null);
});
