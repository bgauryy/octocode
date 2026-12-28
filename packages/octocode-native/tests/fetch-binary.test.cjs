'use strict';

const assert = require('node:assert/strict');
const { after, test } = require('node:test');
const { createHash } = require('node:crypto');
const { execFileSync } = require('node:child_process');
const {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} = require('node:fs');
const nodePath = require('node:path');
const { tmpdir } = require('node:os');
const {
  authForRegistry,
  extractTarFile,
  fetchNativeBinary,
  registryFor,
  reportsVersion,
  sameVersion,
  sanitizeUrl,
} = require('../bin/fetch-binary.cjs');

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
  writeFileSync(nodePath.join(root, 'package', 'octocode-mcp'), BINARY, {
    mode: 0o755,
  });
  const archive = nodePath.join(root, 'pkg.tgz');
  execFileSync('tar', ['-czf', archive, '-C', root, 'package']);
  return readFileSync(archive);
}

function registry(bytes, { integrity } = {}) {
  const calls = [];
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  const fetch = async url => {
    calls.push(url);
    if (url.endsWith('.tgz'))
      return { ok: true, arrayBuffer: async () => bytes };
    return {
      ok: true,
      json: async () => ({
        dist: {
          tarball: 'https://cdn.example/pkg.tgz',
          integrity: integrity ?? sha512,
        },
      }),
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

const pad = data =>
  Buffer.concat([data, Buffer.alloc((512 - (data.length % 512)) % 512)]);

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
  assert.equal(
    reportsVersion('octocode 1.2.3', '1.2.3'),
    false,
    'the program name is octocode-mcp'
  );
  assert.equal(sameVersion('1.2.3+0a1b', '1.2.3'), true);
  assert.equal(sameVersion('1.2.3+0A1B', '1.2.3'), false);
  assert.equal(sameVersion('9.9.9', '1.2.3'), false);
});

test('accepts a binary that reports the pinned version with its fingerprint', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball());
  const path = await fetchNativeBinary(
    options(home, fetch, () => `octocode-mcp ${VERSION}+01a553b7\n`)
  );
  assert.ok(existsSync(path));
});

test('registryFor follows the scope registry, then the default registry, like npm', () => {
  const name = '@octocodeai/octocode-native-linux-x64-gnu';
  assert.equal(registryFor(name, {}), 'https://registry.npmjs.org/');
  assert.equal(
    registryFor(name, { npm_config_registry: 'https://mirror.example/npm' }),
    'https://mirror.example/npm/'
  );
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

  assert.equal(
    path,
    nodePath.join(home, 'native', VERSION, SUFFIX, 'octocode-mcp')
  );
  assert.deepEqual(readFileSync(path), BINARY);
  if (process.platform !== 'win32')
    assert.equal(statSync(path).mode & 0o111, 0o111);
  assert.deepEqual(calls, [
    'https://registry.npmjs.org/@octocodeai%2foctocode-native-linux-x64-gnu/1.2.3',
    'https://cdn.example/pkg.tgz',
  ]);
  assert.deepEqual(
    readdirSync(nodePath.join(home, 'native', VERSION, SUFFIX)),
    ['octocode-mcp']
  );

  assert.equal(await fetchNativeBinary(options(home, fetch)), path);
  assert.equal(calls.length, 2, 'the cached binary needs no network');
});

test('refuses a tarball whose sha512 does not match the registry', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball(), {
    integrity: `sha512-${Buffer.alloc(64).toString('base64')}`,
  });
  await assert.rejects(
    fetchNativeBinary(options(home, fetch)),
    /integrity mismatch/
  );
  assert.equal(
    existsSync(nodePath.join(home, 'native', VERSION, SUFFIX, 'octocode-mcp')),
    false
  );
});

test('refuses a binary that reports another version and leaves no file behind', async () => {
  const home = tempDir('octocode-home-');
  const { fetch } = registry(tarball());
  await assert.rejects(
    fetchNativeBinary(options(home, fetch, () => 'octocode-mcp 9.9.9')),
    /reports 'octocode-mcp 9\.9\.9', expected 'octocode-mcp 1\.2\.3'/
  );
  assert.deepEqual(
    readdirSync(nodePath.join(home, 'native', VERSION, SUFFIX)),
    []
  );
});

test('names the HTTP failure', async () => {
  const home = tempDir('octocode-home-');
  await assert.rejects(
    fetchNativeBinary(options(home, notFound)),
    /answered HTTP 404/
  );
});

test('extractTarFile reads a pax long path and misses an absent file', () => {
  const long = `package/${'d/'.repeat(60)}octocode-mcp`;
  const record = ` path=${long}\n`;
  const pax = Buffer.from(
    `${record.length + String(record.length + 3).length}${record}`
  );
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

test('extractTarFile rejects negative, malformed, and truncated tar sizes without looping', () => {
  const negHeader = Buffer.alloc(512);
  negHeader.write('package/octocode-mcp', 0);
  negHeader.write('-1000', 124);
  negHeader.write('0', 156);
  assert.equal(
    extractTarFile(
      Buffer.concat([negHeader, Buffer.alloc(1024)]),
      'package/octocode-mcp'
    ),
    null
  );

  const badOctal = Buffer.alloc(512);
  badOctal.write('package/octocode-mcp', 0);
  badOctal.write('notoctal', 124);
  badOctal.write('0', 156);
  assert.equal(
    extractTarFile(
      Buffer.concat([badOctal, Buffer.alloc(1024)]),
      'package/octocode-mcp'
    ),
    null
  );

  // Header claims 4096 bytes, buffer only holds 512 bytes of payload.
  const truncated = Buffer.concat([
    tarHeader('package/octocode-mcp', 4096, '0'),
    Buffer.alloc(512),
  ]);
  assert.equal(extractTarFile(truncated, 'package/octocode-mcp'), null);
});

test('extractTarFile normalizes leading ./ and supports GNU type L LongLink headers', () => {
  const body = Buffer.from('native-bin');
  const dottedTar = Buffer.concat([
    tarHeader('./package/octocode-mcp', body.length, '0'),
    pad(body),
    Buffer.alloc(1024),
  ]);
  assert.deepEqual(extractTarFile(dottedTar, 'package/octocode-mcp'), body);

  const longName = `./package/${'sub/'.repeat(30)}octocode-mcp`;
  const longPayload = Buffer.from(`${longName}\0`);
  const gnuTar = Buffer.concat([
    tarHeader('././@LongLink', longPayload.length, 'L'),
    pad(longPayload),
    tarHeader('truncated', body.length, '0'),
    pad(body),
    Buffer.alloc(1024),
  ]);
  assert.deepEqual(extractTarFile(gnuTar, longName.slice(2)), body);
});

test('sanitizeUrl strips credentials from logs and error messages', async () => {
  assert.equal(
    sanitizeUrl('https://alice:s3cr3t@npm.corp.example/pkg'),
    'https://npm.corp.example/pkg'
  );
  assert.equal(
    sanitizeUrl(
      'https://registry.npmjs.org/@octocodeai%2foctocode-native-linux-x64-gnu/1.2.3'
    ),
    'https://registry.npmjs.org/@octocodeai%2foctocode-native-linux-x64-gnu/1.2.3'
  );

  const home = tempDir('octocode-home-');
  const logs = [];
  await assert.rejects(
    fetchNativeBinary({
      ...options(home, notFound),
      env: { npm_config_registry: 'https://alice:s3cr3t@npm.corp.example/' },
      log: line => logs.push(line),
    }),
    err => {
      assert.doesNotMatch(err.message, /alice|s3cr3t/);
      assert.match(err.message, /https:\/\/npm\.corp\.example\//);
      return true;
    }
  );
  assert.ok(logs.length > 0);
  for (const line of logs) {
    assert.doesNotMatch(line, /alice|s3cr3t/);
    assert.match(line, /https:\/\/npm\.corp\.example\//);
  }
});

test('refuses https to http protocol downgrade redirects', async () => {
  const home = tempDir('octocode-home-');
  const downgradeFetch = async () => ({
    ok: true,
    status: 200,
    url: 'http://insecure.example/metadata',
    json: async () => ({}),
  });
  await assert.rejects(
    fetchNativeBinary(options(home, downgradeFetch)),
    /protocol downgrade/
  );
});

test('reads scoped registry and auth from .npmrc and strips Authorization on cross-origin redirects', async () => {
  const userHome = tempDir('octocode-user-');
  const projectDir = tempDir('octocode-proj-');
  const cacheHome = tempDir('octocode-cache-');

  writeFileSync(
    nodePath.join(userHome, '.npmrc'),
    [
      'registry=https://user-default.example/',
      '//corp.example/npm/:_authToken=${CORP_NPM_TOKEN}',
      '//other.example/:_auth=dXNlcjpwYXNz',
    ].join('\n')
  );
  writeFileSync(
    nodePath.join(projectDir, '.npmrc'),
    ['@octocodeai:registry=https://corp.example/npm'].join('\n')
  );

  const env = { HOME: userHome, CORP_NPM_TOKEN: 'tok_secret_123' };
  const name = '@octocodeai/octocode-native-linux-x64-gnu';
  assert.equal(registryFor(name, env, projectDir), 'https://corp.example/npm/');
  assert.deepEqual(
    authForRegistry('https://corp.example/npm/', env, projectDir),
    {
      header: 'Bearer tok_secret_123',
      origin: 'https://corp.example',
    }
  );
  assert.deepEqual(authForRegistry('https://other.example/', env, projectDir), {
    header: 'Basic dXNlcjpwYXNz',
    origin: 'https://other.example',
  });

  const bytes = tarball();
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  const seen = [];
  const authFetch = async (url, init) => {
    seen.push({
      url,
      auth: init?.headers?.Authorization ?? null,
      redirect: init?.redirect,
    });
    if (url.startsWith('https://corp.example/npm/@octocodeai')) {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          dist: {
            tarball: 'https://corp.example/npm/redirect.tgz',
            integrity: sha512,
          },
        }),
      };
    }
    if (url === 'https://corp.example/npm/redirect.tgz') {
      return {
        ok: false,
        status: 302,
        headers: new Headers({
          location: 'https://cdn.external.example/pkg.tgz',
        }),
      };
    }
    if (url === 'https://cdn.external.example/pkg.tgz') {
      return { ok: true, status: 200, arrayBuffer: async () => bytes };
    }
    return { ok: false, status: 404 };
  };

  const binPath = await fetchNativeBinary({
    ...options(cacheHome, authFetch),
    env,
    cwd: projectDir,
  });
  assert.ok(existsSync(binPath));
  assert.deepEqual(seen, [
    {
      url: 'https://corp.example/npm/@octocodeai%2foctocode-native-linux-x64-gnu/1.2.3',
      auth: 'Bearer tok_secret_123',
      redirect: 'manual',
    },
    {
      url: 'https://corp.example/npm/redirect.tgz',
      auth: 'Bearer tok_secret_123',
      redirect: 'manual',
    },
    {
      url: 'https://cdn.external.example/pkg.tgz',
      auth: null,
      redirect: 'follow',
    },
  ]);
});

test('passes a proxy dispatcher when HTTPS_PROXY is configured', async () => {
  const home = tempDir('octocode-home-');
  const bytes = tarball();
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  let sawDispatcher = false;
  const proxyFetch = async (url, init) => {
    if (init?.dispatcher) sawDispatcher = true;
    if (url.endsWith('.tgz'))
      return { ok: true, status: 200, arrayBuffer: async () => bytes };
    return {
      ok: true,
      status: 200,
      json: async () => ({
        dist: { tarball: 'https://cdn.example/pkg.tgz', integrity: sha512 },
      }),
    };
  };
  await fetchNativeBinary({
    ...options(home, proxyFetch),
    env: { HTTPS_PROXY: 'http://127.0.0.1:8888' },
  });
  assert.equal(sawDispatcher, true);
});

test('re-fetches when cached destination is empty, non-executable, or a directory', async () => {
  const home = tempDir('octocode-home-');
  const dir = nodePath.join(home, 'native', VERSION, SUFFIX);
  const dest = nodePath.join(dir, 'octocode-mcp');
  mkdirSync(dir, { recursive: true });

  // 1. 0-byte cached file
  writeFileSync(dest, '', { mode: 0o755 });
  const r1 = registry(tarball());
  await fetchNativeBinary(options(home, r1.fetch));
  assert.equal(r1.calls.length, 2);
  assert.deepEqual(readFileSync(dest), BINARY);

  // 2. Non-executable cached file (POSIX)
  if (process.platform !== 'win32') {
    chmodSync(dest, 0o644);
    const r2 = registry(tarball());
    await fetchNativeBinary(options(home, r2.fetch));
    assert.equal(r2.calls.length, 2);
    assert.equal(statSync(dest).mode & 0o111, 0o111);
  }

  // 3. Directory at destination
  rmSync(dest, { force: true });
  mkdirSync(dest);
  const r3 = registry(tarball());
  await fetchNativeBinary(options(home, r3.fetch));
  assert.equal(r3.calls.length, 2);
  assert.ok(statSync(dest).isFile());
});

test('deduplicates concurrent in-process downloads and sweeps stale temp files', async () => {
  const home = tempDir('octocode-home-');
  const dir = nodePath.join(home, 'native', VERSION, SUFFIX);
  mkdirSync(dir, { recursive: true });
  const staleTmp = nodePath.join(dir, '.octocode-mcp.1.old.tmp');
  const freshTmp = nodePath.join(dir, '.octocode-mcp.2.fresh.tmp');
  writeFileSync(staleTmp, 'old');
  writeFileSync(freshTmp, 'new');
  const oldTime = new Date(Date.now() - 20 * 60 * 1000);
  utimesSync(staleTmp, oldTime, oldTime);

  const bytes = tarball();
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  let fetches = 0;
  const slowFetch = async url => {
    fetches += 1;
    await new Promise(resolve => setTimeout(resolve, 40));
    if (url.endsWith('.tgz'))
      return { ok: true, status: 200, arrayBuffer: async () => bytes };
    return {
      ok: true,
      status: 200,
      json: async () => ({
        dist: { tarball: 'https://cdn.example/pkg.tgz', integrity: sha512 },
      }),
    };
  };

  const results = await Promise.all([
    fetchNativeBinary(options(home, slowFetch)),
    fetchNativeBinary(options(home, slowFetch)),
    fetchNativeBinary(options(home, slowFetch)),
  ]);
  assert.equal(
    fetches,
    2,
    'only one metadata + tarball fetch for 3 concurrent callers'
  );
  assert.equal(new Set(results).size, 1);
  assert.equal(existsSync(staleTmp), false, 'stale temp file was swept');
  assert.equal(existsSync(freshTmp), true, 'fresh temp file was kept');
});

test('recovers stale cross-process lockfile and waits for live lockfile holder', async () => {
  const home = tempDir('octocode-home-');
  const dir = nodePath.join(home, 'native', VERSION, SUFFIX);
  const dest = nodePath.join(dir, 'octocode-mcp');
  const lock = `${dest}.lock`;
  mkdirSync(dir, { recursive: true });

  // Stale lock (non-existent PID 999999999) is recovered immediately.
  writeFileSync(lock, '999999999\n');
  const r1 = registry(tarball());
  const p1 = await fetchNativeBinary(options(home, r1.fetch));
  assert.equal(p1, dest);
  assert.equal(r1.calls.length, 2);
  assert.equal(existsSync(lock), false);

  // Live lock (current PID) causes waiter to poll until holder publishes binary without downloading.
  rmSync(dest, { force: true });
  writeFileSync(lock, `${process.pid}\n`);
  const r2 = registry(tarball());
  setTimeout(() => {
    writeFileSync(dest, BINARY, { mode: 0o755 });
    rmSync(lock, { force: true });
  }, 60);
  const p2 = await fetchNativeBinary({
    ...options(home, r2.fetch),
    timeoutMs: 5_000,
  });
  assert.equal(p2, dest);
  assert.equal(
    r2.calls.length,
    0,
    'waited for lock holder instead of downloading again'
  );
});

test('respects total timeoutMs budget', async () => {
  const home = tempDir('octocode-home-');
  const hangingFetch = (_url, init) =>
    new Promise((_, reject) => {
      init.signal.addEventListener('abort', () =>
        reject(init.signal.reason ?? new Error('aborted'))
      );
    });
  await assert.rejects(
    fetchNativeBinary({ ...options(home, hangingFetch), timeoutMs: 80 }),
    /TimeoutError|aborted|timed out/i
  );
});

test('streams chunked Web ReadableStream tarballs and rejects bad sha512 without publishing or running binary', async () => {
  const bytes = tarball();
  const sha512 = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;

  function chunkedWebStream(buf, chunkSize = 17) {
    let offset = 0;
    return new ReadableStream({
      pull(controller) {
        if (offset >= buf.length) {
          controller.close();
          return;
        }
        controller.enqueue(buf.subarray(offset, offset + chunkSize));
        offset += chunkSize;
      },
    });
  }

  function streamingFetch(integrity) {
    return async url => {
      if (url.endsWith('.tgz')) {
        return {
          ok: true,
          status: 200,
          body: chunkedWebStream(bytes, 17),
          arrayBuffer: async () => {
            throw new Error('must stream response.body instead of buffering arrayBuffer()');
          },
        };
      }
      return {
        ok: true,
        status: 200,
        json: async () => ({
          dist: {
            tarball: 'https://cdn.example/pkg.tgz',
            integrity,
          },
        }),
      };
    };
  }

  // 1. Valid streaming tarball succeeds without calling arrayBuffer().
  const okHome = tempDir('octocode-stream-ok-');
  const okPath = await fetchNativeBinary(
    options(okHome, streamingFetch(sha512))
  );
  assert.deepEqual(readFileSync(okPath), BINARY);

  // 2. Bad sha512 rejects before executing run() or publishing destination, leaving no staging files.
  const badHome = tempDir('octocode-stream-bad-');
  let ranBinary = false;
  await assert.rejects(
    fetchNativeBinary(
      options(
        badHome,
        streamingFetch(`sha512-${Buffer.alloc(64).toString('base64')}`),
        () => {
          ranBinary = true;
          return `octocode-mcp ${VERSION}\n`;
        }
      )
    ),
    /integrity mismatch/
  );
  assert.equal(ranBinary, false, 'unverified binary must never be executed');
  const badDir = nodePath.join(badHome, 'native', VERSION, SUFFIX);
  assert.deepEqual(readdirSync(badDir), []);
});
