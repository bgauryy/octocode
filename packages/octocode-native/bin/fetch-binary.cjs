'use strict';

/**
 * Fallback for a skipped platform package (`--omit=optional`, a lockfile written
 * on another platform): download this platform's package from the npm registry
 * the user configured, verify the registry's sha512 integrity, and keep its
 * binary under `<home>/native/<version>/<suffix>/`. It runs at first launch, not
 * in a postinstall script, so it also works where install scripts are disabled
 * (pnpm 10, `--ignore-scripts`). The trust is that of `npm install`: registry
 * metadata over HTTPS and the integrity hash it publishes.
 */

const { createHash, randomBytes } = require('crypto');
const { execFileSync } = require('child_process');
const {
  accessSync,
  chmodSync,
  closeSync,
  constants: fsConstants,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeSync,
} = require('fs');
const http = require('node:http');
const https = require('node:https');
const nodePath = require('node:path');
const { Readable, Transform, Writable } = require('node:stream');
const { pipeline } = require('node:stream/promises');
const tls = require('node:tls');
const { createGunzip } = require('zlib');
const {
  NATIVE_BINARY,
  PLATFORMS,
  executableName,
  platformPackageName,
} = require('./platform.cjs');

const DEFAULT_REGISTRY = 'https://registry.npmjs.org/';
const METADATA_TIMEOUT_MS = 30_000;
const TARBALL_TIMEOUT_MS = 300_000;
const MAX_DECOMPRESSED_TAR_BYTES = 256 * 1024 * 1024;
const MAX_COMPRESSED_TARBALL_BYTES = MAX_DECOMPRESSED_TAR_BYTES;
const MAX_TAR_META_BYTES = 64 * 1024;
const MAX_REDIRECTS = 10;
const STALE_TMP_MS = 10 * 60 * 1000;
const STALE_LOCK_MS = 5 * 60 * 1000;

/** In-process deduplication keyed by cached binary destination path. */
const inFlight = new Map();

/** Strip userinfo credentials from a URL before logging or embedding in error messages. */
function sanitizeUrl(rawUrl) {
  try {
    const parsed = new URL(rawUrl);
    if (!parsed.username && !parsed.password) return String(rawUrl);
    parsed.username = '';
    parsed.password = '';
    return parsed.toString();
  } catch {
    return String(rawUrl).replace(/([a-z][a-z0-9+.-]*:\/\/)[^/@\s]+@/gi, '$1');
  }
}

/** Expand `${ENV_VAR}` placeholders in an `.npmrc` value using `env`. */
function expandEnvVars(value, env) {
  return value.replace(/\$\{([^}]+)\}/g, (_, varName) => env[varName] ?? '');
}

/** Parse one `.npmrc` file into an ordered list of `[key, value]` entries. */
function parseNpmrc(text, env) {
  const entries = [];
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#') || line.startsWith(';')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim();
    let val = line.slice(eq + 1).trim();
    if (
      (val.startsWith('"') && val.endsWith('"') && val.length >= 2) ||
      (val.startsWith("'") && val.endsWith("'") && val.length >= 2)
    ) {
      val = val.slice(1, -1);
    }
    entries.push([key, expandEnvVars(val, env)]);
  }
  return entries;
}

/** Read user (`~/.npmrc`) then project (`<cwd>/.npmrc`) entries; later entries win. */
function loadNpmrc(env, cwd) {
  const map = new Map();
  const candidates = [];
  const userConfig = env.npm_config_userconfig?.trim();
  if (userConfig) {
    candidates.push(userConfig);
  } else {
    const userHome = env.HOME || env.USERPROFILE;
    if (userHome) candidates.push(nodePath.join(userHome, '.npmrc'));
  }
  const projectDir = cwd ?? process.cwd();
  if (projectDir) candidates.push(nodePath.join(projectDir, '.npmrc'));

  for (const filePath of candidates) {
    try {
      if (!statSync(filePath, { throwIfNoEntry: false })?.isFile()) continue;
      const content = readFileSync(filePath, 'utf8');
      for (const [key, val] of parseNpmrc(content, env)) {
        map.set(key, val);
      }
    } catch {
      // Unreadable .npmrc is ignored just like absent.
    }
  }
  return map;
}

/** The registry npm would use for the package's scope, from npm's exported config and `.npmrc`. */
function registryFor(name, env, cwd) {
  const scope = name.startsWith('@') ? name.slice(0, name.indexOf('/')) : null;
  const npmrc = loadNpmrc(env, cwd);
  const configured =
    (scope && env[`npm_config_${scope}:registry`]?.trim()) ||
    (scope && npmrc.get(`${scope}:registry`)?.trim()) ||
    env.npm_config_registry?.trim() ||
    npmrc.get('registry')?.trim() ||
    DEFAULT_REGISTRY;
  return configured.endsWith('/') ? configured : `${configured}/`;
}

/**
 * Resolve an `Authorization` header (`Bearer ...` or `Basic ...`) for `registryUrl`
 * from `.npmrc` (`//<host>/<path>:_authToken` or `:_auth`) or matching `npm_config_*` env.
 */
function authForRegistry(registryUrl, env, cwd) {
  let parsed;
  try {
    parsed = new URL(registryUrl);
  } catch {
    return null;
  }
  const targetHost = parsed.host.toLowerCase();
  const targetPath = parsed.pathname.endsWith('/')
    ? parsed.pathname
    : `${parsed.pathname}/`;
  const npmrc = loadNpmrc(env, cwd);

  // Merge env overrides (`npm_config_//host/path:_authToken`) on top of `.npmrc`.
  const allEntries = [...npmrc.entries()];
  for (const [envKey, envVal] of Object.entries(env)) {
    if (!envKey.startsWith('npm_config_//') || !envVal) continue;
    allEntries.push([envKey.slice('npm_config_'.length), envVal]);
  }

  let best = null;
  for (const [key, value] of allEntries) {
    if (!value) continue;
    const match = /^\/\/([^:]+):(_authToken|_auth)$/.exec(key);
    if (!match) continue;
    const [, hostAndPath, kind] = match;
    const slash = hostAndPath.indexOf('/');
    const keyHost = (
      slash === -1 ? hostAndPath : hostAndPath.slice(0, slash)
    ).toLowerCase();
    let keyPath = slash === -1 ? '/' : hostAndPath.slice(slash);
    if (!keyPath.endsWith('/')) keyPath = `${keyPath}/`;
    if (keyHost !== targetHost || !targetPath.startsWith(keyPath)) continue;
    const score = keyPath.length * 2 + (kind === '_authToken' ? 1 : 0);
    if (!best || score >= best.score) {
      best = {
        score,
        header: kind === '_authToken' ? `Bearer ${value}` : `Basic ${value}`,
      };
    }
  }
  return best ? { header: best.header, origin: parsed.origin } : null;
}

function loadEnvHttpProxyAgent() {
  try {
    const modName = 'undici';
    const mod = require(modName);
    return typeof mod?.EnvHttpProxyAgent === 'function'
      ? mod.EnvHttpProxyAgent
      : null;
  } catch {
    return null;
  }
}

function proxyEnvSettings(env) {
  const httpProxy =
    (env.HTTP_PROXY || env.http_proxy || '').trim() || undefined;
  const httpsProxy =
    (env.HTTPS_PROXY || env.https_proxy || '').trim() || undefined;
  const noProxy = (env.NO_PROXY || env.no_proxy || '').trim() || undefined;
  if (!httpProxy && !httpsProxy) return null;
  return { httpProxy, httpsProxy, noProxy };
}

function createProxyDispatcher(env) {
  const settings = proxyEnvSettings(env);
  if (!settings) return null;
  const EnvHttpProxyAgent = loadEnvHttpProxyAgent();
  if (!EnvHttpProxyAgent) return null;
  try {
    return new EnvHttpProxyAgent(settings);
  } catch {
    return null;
  }
}

function shouldBypassProxy(targetUrl, noProxy) {
  if (!noProxy) return false;
  const host = targetUrl.hostname.toLowerCase();
  const port =
    targetUrl.port || (targetUrl.protocol === 'https:' ? '443' : '80');
  for (const rawEntry of noProxy.split(',')) {
    const entry = rawEntry.trim().toLowerCase();
    if (!entry) continue;
    if (entry === '*') return true;
    const [rawHost, entryPort] = entry.split(':');
    if (entryPort && entryPort !== port) continue;
    const pattern = rawHost.startsWith('.') ? rawHost.slice(1) : rawHost;
    if (host === pattern || host.endsWith(`.${pattern}`)) return true;
  }
  return false;
}

/** Built-in Node HTTP/HTTPS proxy fallback when `undici` is unavailable. */
function requestViaProxy(targetUrlStr, init, settings) {
  const target = new URL(targetUrlStr);
  if (shouldBypassProxy(target, settings.noProxy)) {
    return fetch(targetUrlStr, init);
  }
  const proxyStr =
    target.protocol === 'https:'
      ? settings.httpsProxy || settings.httpProxy
      : settings.httpProxy;
  if (!proxyStr) return fetch(targetUrlStr, init);
  const proxy = new URL(proxyStr);
  const proxyAuth =
    proxy.username || proxy.password
      ? `Basic ${Buffer.from(`${decodeURIComponent(proxy.username)}:${decodeURIComponent(proxy.password)}`).toString('base64')}`
      : null;

  return new Promise((resolve, reject) => {
    const signal = init.signal;
    if (signal?.aborted) {
      reject(signal.reason ?? new Error('request aborted'));
      return;
    }
    let settled = false;
    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener('abort', onAbort);
      if (err) reject(err);
      else resolve(val);
    };
    let activeReq = null;
    const onAbort = () => {
      activeReq?.destroy(signal.reason ?? new Error('request aborted'));
      finish(signal.reason ?? new Error('request aborted'));
    };
    signal?.addEventListener('abort', onAbort, { once: true });

    const handleResponse = res => {
      const status = res.statusCode ?? 0;
      const headers = new Headers();
      for (const [k, v] of Object.entries(res.headers)) {
        if (Array.isArray(v)) {
          for (const item of v) headers.append(k, item);
        } else if (v !== undefined) {
          headers.set(k, v);
        }
      }
      const collectBody = () =>
        new Promise((resBody, rejBody) => {
          const chunks = [];
          res.on('data', chunk => chunks.push(chunk));
          res.on('error', rejBody);
          res.on('end', () => resBody(Buffer.concat(chunks)));
        });
      finish(null, {
        ok: status >= 200 && status < 300,
        status,
        url: targetUrlStr,
        headers,
        body: res,
        json: async () => JSON.parse((await collectBody()).toString('utf8')),
        arrayBuffer: async () => {
          const body = await collectBody();
          return body.buffer.slice(
            body.byteOffset,
            body.byteOffset + body.byteLength
          );
        },
      });
    };

    const reqHeaders = { ...init.headers };
    if (target.protocol === 'http:') {
      if (proxyAuth) reqHeaders['proxy-authorization'] = proxyAuth;
      reqHeaders.host = target.host;
      activeReq = http.request(
        {
          host: proxy.hostname,
          port: Number(proxy.port) || 80,
          method: 'GET',
          path: targetUrlStr,
          headers: reqHeaders,
        },
        handleResponse
      );
      activeReq.on('error', err => finish(err));
      activeReq.end();
      return;
    }

    const authority = `${target.hostname}:${target.port || '443'}`;
    const connectHeaders = { host: authority };
    if (proxyAuth) connectHeaders['proxy-authorization'] = proxyAuth;
    const connectReq = http.request({
      host: proxy.hostname,
      port: Number(proxy.port) || 80,
      method: 'CONNECT',
      path: authority,
      headers: connectHeaders,
    });
    activeReq = connectReq;
    connectReq.on('error', err => finish(err));
    connectReq.on('connect', (res, socket) => {
      if (res.statusCode !== 200) {
        socket.destroy();
        finish(
          new Error(
            `proxy CONNECT to ${authority} answered HTTP ${res.statusCode}`
          )
        );
        return;
      }
      const tlsSocket = tls.connect({ socket, servername: target.hostname });
      activeReq = https.request(
        {
          hostname: target.hostname,
          port: Number(target.port) || 443,
          method: 'GET',
          path: `${target.pathname}${target.search}`,
          headers: reqHeaders,
          createConnection: () => tlsSocket,
        },
        handleResponse
      );
      activeReq.on('error', err => finish(err));
      activeReq.end();
    });
    connectReq.end();
  });
}

function assertNoProtocolDowngrade(fromUrl, toUrl) {
  if (!toUrl) return;
  let fromParsed;
  let toParsed;
  try {
    fromParsed = new URL(fromUrl);
    toParsed = new URL(toUrl, fromUrl);
  } catch {
    return;
  }
  if (fromParsed.protocol === 'https:' && toParsed.protocol === 'http:') {
    throw new Error(
      `refused protocol downgrade redirect from ${sanitizeUrl(fromUrl)} to ${sanitizeUrl(toParsed.toString())}`
    );
  }
}

async function get(
  fetchImpl,
  url,
  timeoutMs,
  { auth = null, dispatcher = null, proxySettings = null } = {}
) {
  let currentUrl = url;
  const deadline = Date.now() + timeoutMs;

  for (let redirects = 0; redirects <= MAX_REDIRECTS; redirects += 1) {
    const remaining = deadline - Date.now();
    if (remaining <= 0) {
      throw new Error(
        `GET ${sanitizeUrl(currentUrl)} timed out after ${timeoutMs}ms`
      );
    }
    let currentOrigin = null;
    try {
      currentOrigin = new URL(currentUrl).origin;
    } catch {
      currentOrigin = null;
    }
    const sendAuth = Boolean(
      auth && currentOrigin && currentOrigin === auth.origin
    );
    const useManualRedirect =
      sendAuth || Boolean(proxySettings && !dispatcher && fetchImpl === fetch);
    const init = {
      signal: AbortSignal.timeout(remaining),
      redirect: useManualRedirect ? 'manual' : 'follow',
    };
    if (sendAuth) {
      init.headers = { Authorization: auth.header };
    }
    if (dispatcher) {
      init.dispatcher = dispatcher;
    }

    const response =
      proxySettings && !dispatcher && fetchImpl === fetch
        ? await requestViaProxy(currentUrl, init, proxySettings)
        : await fetchImpl(currentUrl, init);

    if (response.url) {
      assertNoProtocolDowngrade(currentUrl, response.url);
    }

    if (useManualRedirect && response.status >= 300 && response.status < 400) {
      const location = response.headers?.get?.('location');
      if (!location) {
        throw new Error(
          `GET ${sanitizeUrl(currentUrl)} answered HTTP ${response.status} without Location header`
        );
      }
      const nextUrl = new URL(location, currentUrl).toString();
      assertNoProtocolDowngrade(currentUrl, nextUrl);
      currentUrl = nextUrl;
      continue;
    }

    if (!response.ok) {
      throw new Error(
        `GET ${sanitizeUrl(currentUrl)} answered HTTP ${response.status}`
      );
    }
    return response;
  }

  throw new Error(
    `GET ${sanitizeUrl(url)} exceeded ${MAX_REDIRECTS} redirects`
  );
}

function parseExpectedSha512(integrity, url) {
  const safeUrl = sanitizeUrl(url);
  const expected = String(integrity ?? '')
    .split(/\s+/)
    .find(entry => entry.startsWith('sha512-'));
  if (!expected)
    throw new Error(`registry metadata for ${safeUrl} has no sha512 integrity`);
  return expected;
}

function verifyIntegrity(bytes, integrity, url) {
  const safeUrl = sanitizeUrl(url);
  const expected = parseExpectedSha512(integrity, url);
  const actual = `sha512-${createHash('sha512').update(bytes).digest('base64')}`;
  if (actual !== expected)
    throw new Error(
      `integrity mismatch for ${safeUrl}: expected ${expected}, got ${actual}`
    );
}

function cString(block, start, end) {
  const field = block.subarray(start, end);
  const nul = field.indexOf(0);
  return field.subarray(0, nul === -1 ? field.length : nul).toString('utf8');
}

/** The `path` record of a pax extended header, when present. */
function paxPath(data) {
  for (const record of data.toString('utf8').split('\n')) {
    const match = /^\d+ path=(.*)$/.exec(record);
    if (match) return match[1];
  }
  return null;
}

function isUnsafeTarPath(name) {
  if (!name || name.startsWith('/') || name.includes('\0')) return true;
  return name.split(/[\\/]/).includes('..');
}

function writeAllSync(fd, buffer, offset, length) {
  let written = 0;
  while (written < length) {
    written += writeSync(fd, buffer, offset + written, length - written);
  }
}

/**
 * Streaming tar extractor that writes only the matching regular file (`wanted`)
 * directly to `stagedPath`, rejecting symlinks/hardlinks/traversal and ignoring
 * all other archive entries without buffering the archive in memory.
 */
function createTarFileExtractor(wanted, stagedPath) {
  const wantedNormalized = wanted.replace(/^(?:\.\/)+/, '');
  const headerBuf = Buffer.allocUnsafe(512);
  let headerFilled = 0;
  let state = 'HEADER';
  let remaining = 0;
  let pendingPadding = 0;
  let override = null;
  let metaType = null;
  let metaChunks = [];
  let fd = null;
  let foundFile = false;

  const closeFd = () => {
    if (fd !== null) {
      const toClose = fd;
      fd = null;
      closeSync(toClose);
    }
  };

  return {
    push(chunk) {
      let pos = 0;
      while (pos < chunk.length && state !== 'DONE') {
        if (state === 'HEADER') {
          const need = 512 - headerFilled;
          const take = Math.min(need, chunk.length - pos);
          chunk.copy(headerBuf, headerFilled, pos, pos + take);
          headerFilled += take;
          pos += take;
          if (headerFilled < 512) continue;
          headerFilled = 0;

          if (headerBuf.every(byte => byte === 0)) {
            state = 'DONE';
            break;
          }
          const sizeText = cString(headerBuf, 124, 136).trim();
          if (sizeText && !/^[0-7]+$/.test(sizeText)) {
            state = 'DONE';
            break;
          }
          const size = sizeText ? Number.parseInt(sizeText, 8) : 0;
          if (!Number.isSafeInteger(size) || size < 0) {
            state = 'DONE';
            break;
          }
          const type = String.fromCharCode(headerBuf[156] || 0x30);
          const prefix = cString(headerBuf, 345, 500);
          const rawName =
            override ??
            (prefix
              ? `${prefix}/${cString(headerBuf, 0, 100)}`
              : cString(headerBuf, 0, 100));
          const name = rawName.replace(/^(?:\.\/)+/, '');
          const padding = (512 - (size % 512)) % 512;

          if (type === 'x' || type === 'L') {
            if (size > MAX_TAR_META_BYTES) {
              override = null;
              remaining = size + padding;
              state = remaining > 0 ? 'SKIP' : 'HEADER';
            } else if (size === 0) {
              override = null;
              remaining = padding;
              state = remaining > 0 ? 'SKIP' : 'HEADER';
            } else {
              metaType = type;
              metaChunks = [];
              remaining = size;
              pendingPadding = padding;
              state = 'META';
            }
            continue;
          }

          override = null;
          if (
            !foundFile &&
            (type === '0' || type === '\0') &&
            !isUnsafeTarPath(name) &&
            name === wantedNormalized
          ) {
            fd = openSync(stagedPath, 'wx', 0o755);
            if (size === 0) {
              closeFd();
              foundFile = true;
              state = 'DONE';
            } else {
              remaining = size;
              pendingPadding = padding;
              state = 'FILE_DATA';
            }
          } else {
            remaining = size + padding;
            state = remaining > 0 ? 'SKIP' : 'HEADER';
          }
        } else if (state === 'META') {
          const take = Math.min(remaining, chunk.length - pos);
          metaChunks.push(Buffer.from(chunk.subarray(pos, pos + take)));
          pos += take;
          remaining -= take;
          if (remaining === 0) {
            const metaBuf = Buffer.concat(metaChunks);
            metaChunks = [];
            override =
              metaType === 'x'
                ? paxPath(metaBuf)
                : cString(metaBuf, 0, metaBuf.length);
            remaining = pendingPadding;
            pendingPadding = 0;
            state = remaining > 0 ? 'SKIP' : 'HEADER';
          }
        } else if (state === 'FILE_DATA') {
          const take = Math.min(remaining, chunk.length - pos);
          writeAllSync(fd, chunk, pos, take);
          pos += take;
          remaining -= take;
          if (remaining === 0) {
            closeFd();
            foundFile = true;
            state = 'DONE';
          }
        } else if (state === 'SKIP') {
          const take = Math.min(remaining, chunk.length - pos);
          pos += take;
          remaining -= take;
          if (remaining === 0) {
            state = 'HEADER';
          }
        }
      }
    },
    end() {
      if (state === 'FILE_DATA' && remaining > 0) {
        foundFile = false;
      }
      closeFd();
    },
    close() {
      closeFd();
    },
    found() {
      return foundFile;
    },
  };
}

/**
 * Stream a gzipped npm tarball response through SHA-512 hashing, bounded gunzip,
 * and streaming tar extraction directly into `stagedPath`, validating the
 * SHA-512 digest before returning.
 */
async function streamTarballToFile({
  response,
  integrity,
  tarballUrl,
  wanted,
  stagedPath,
}) {
  const expected = parseExpectedSha512(integrity, tarballUrl);
  const safeUrl = sanitizeUrl(tarballUrl);
  const hash = createHash('sha512');
  const gunzip = createGunzip();
  const extractor = createTarFileExtractor(wanted, stagedPath);
  let compressedBytes = 0;
  let uncompressedBytes = 0;

  const source = response.body
    ? typeof response.body.getReader === 'function'
      ? Readable.fromWeb(response.body)
      : response.body
    : Readable.from([Buffer.from(await response.arrayBuffer())]);

  const compressedMeter = new Transform({
    transform(chunk, _encoding, callback) {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
      compressedBytes += buf.length;
      if (compressedBytes > MAX_COMPRESSED_TARBALL_BYTES) {
        callback(
          new Error(
            `tarball ${safeUrl} exceeds ${MAX_COMPRESSED_TARBALL_BYTES} bytes`
          )
        );
        return;
      }
      hash.update(buf);
      callback(null, buf);
    },
  });

  const tarSink = new Writable({
    write(chunk, _encoding, callback) {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
      uncompressedBytes += buf.length;
      if (uncompressedBytes > MAX_DECOMPRESSED_TAR_BYTES) {
        callback(
          new Error(
            `decompressed tarball ${safeUrl} exceeds ${MAX_DECOMPRESSED_TAR_BYTES} bytes`
          )
        );
        return;
      }
      try {
        extractor.push(buf);
        callback();
      } catch (error) {
        callback(error);
      }
    },
    final(callback) {
      try {
        extractor.end();
        callback();
      } catch (error) {
        callback(error);
      }
    },
  });

  try {
    await pipeline(source, compressedMeter, gunzip, tarSink);
  } finally {
    extractor.close();
  }

  const actual = `sha512-${hash.digest('base64')}`;
  if (actual !== expected) {
    throw new Error(
      `integrity mismatch for ${safeUrl}: expected ${expected}, got ${actual}`
    );
  }
  if (!extractor.found()) {
    throw new Error(`${safeUrl} holds no ${wanted}`);
  }
}

/** One regular file from an uncompressed tar archive, or null when absent or malformed. */
function extractTarFile(tar, wanted) {
  const wantedNormalized = wanted.replace(/^(?:\.\/)+/, '');
  let offset = 0;
  let override = null;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every(byte => byte === 0)) return null;
    const sizeText = cString(header, 124, 136).trim();
    if (sizeText && !/^[0-7]+$/.test(sizeText)) return null;
    const size = sizeText ? Number.parseInt(sizeText, 8) : 0;
    if (
      !Number.isSafeInteger(size) ||
      size < 0 ||
      offset + 512 + size > tar.length
    )
      return null;
    const type = String.fromCharCode(header[156] || 0x30);
    const prefix = cString(header, 345, 500);
    const rawName =
      override ??
      (prefix
        ? `${prefix}/${cString(header, 0, 100)}`
        : cString(header, 0, 100));
    const name = rawName.replace(/^(?:\.\/)+/, '');
    const data = tar.subarray(offset + 512, offset + 512 + size);
    offset += 512 + Math.ceil(size / 512) * 512;
    if (type === 'x') {
      override = paxPath(data);
      continue;
    }
    if (type === 'L') {
      override = cString(data, 0, data.length);
      continue;
    }
    override = null;
    if ((type === '0' || type === '\0') && name === wantedNormalized)
      return data;
  }
  return null;
}

/** What `bin --version` prints. */
function versionOutput(bin) {
  return execFileSync(bin, ['--version'], {
    encoding: 'utf8',
    timeout: 30_000,
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
}

/**
 * True when `reported` is `version` or `version+<hex>`: the build metadata is
 * the tool contract fingerprint the binary was built against. Any other
 * suffix, or another version, is not a match. Every reader of a binary's
 * `--version` or an MCP `serverInfo.version` uses this one rule.
 *
 * @param {string} reported
 * @param {string} version
 */
function sameVersion(reported, version) {
  return (
    reported === version ||
    (reported.startsWith(`${version}+`) &&
      /^[0-9a-f]+$/.test(reported.slice(version.length + 1)))
  );
}

/** True when `--version` output is `octocode-mcp <version>`, optionally `+<hex>`. */
function reportsVersion(output, version) {
  const text = output.trim();
  const program = `${NATIVE_BINARY} `;
  return (
    text.startsWith(program) && sameVersion(text.slice(program.length), version)
  );
}

/**
 * Throws unless `bin --version` (through `run`) reports `octocode-mcp <version>`
 * (optionally `+<hex>`): the binary runs on this machine and is the pinned
 * release.
 *
 * @param {string} bin
 * @param {string} version
 * @param {(bin: string) => string} [run]
 */
function verifyBinaryVersion(bin, version, run = versionOutput) {
  const reported = run(bin).trim();
  if (!reportsVersion(reported, version)) {
    throw new Error(
      `${bin} reports '${reported}', expected '${NATIVE_BINARY} ${version}'`
    );
  }
}

/** True when `destination` is a non-empty regular file (and executable on POSIX). */
function isValidCachedBinary(destination, targetOs) {
  try {
    const stat = statSync(destination);
    if (!stat.isFile() || stat.size <= 0) return false;
    if (targetOs !== 'win32' && process.platform !== 'win32') {
      accessSync(destination, fsConstants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

/** Remove stale `.*.tmp` staging leftovers older than 10 minutes in `dir`. */
function sweepStaleTemps(dir, now = Date.now()) {
  try {
    for (const entry of readdirSync(dir)) {
      if (!entry.startsWith('.') || !entry.endsWith('.tmp')) continue;
      const fullPath = nodePath.join(dir, entry);
      try {
        const stat = statSync(fullPath);
        if (stat.isFile() && now - stat.mtimeMs > STALE_TMP_MS) {
          rmSync(fullPath, { force: true });
        }
      } catch {
        // File vanished or inaccessible.
      }
    }
  } catch {
    // Directory absent or unreadable.
  }
}

function isProcessAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code === 'EPERM';
  }
}

function isLockStale(lockPath, now = Date.now()) {
  try {
    const stat = statSync(lockPath);
    if (now - stat.mtimeMs > STALE_LOCK_MS) return true;
    const raw = readFileSync(lockPath, 'utf8').trim();
    const pid = Number.parseInt(raw, 10);
    if (Number.isInteger(pid) && pid > 0 && !isProcessAlive(pid)) return true;
    return false;
  } catch {
    return true;
  }
}

function sleep(ms) {
  return new Promise(resolve => {
    const timer = setTimeout(resolve, ms);
    timer.unref?.();
  });
}

/**
 * Acquire `${destination}.lock` via `wx`, recovering stale locks and polling with
 * short backoff while another process downloads `destination`. Returns `true` if
 * this process now holds the lock, or `false` if `destination` became valid while waiting.
 */
async function acquireDownloadLock(
  lockPath,
  destination,
  targetOs,
  deadline,
  name,
  version
) {
  let delayMs = 25;
  while (true) {
    if (isValidCachedBinary(destination, targetOs)) return false;
    try {
      const fd = openSync(lockPath, 'wx');
      try {
        writeSync(fd, `${process.pid}\n`);
      } finally {
        closeSync(fd);
      }
      return true;
    } catch (error) {
      if (error?.code !== 'EEXIST') throw error;
      if (isLockStale(lockPath)) {
        rmSync(lockPath, { force: true });
        continue;
      }
      const left = deadline !== null ? deadline - Date.now() : Infinity;
      if (left <= 0) {
        throw new Error(
          `timed out waiting for concurrent download of ${name}@${version}`,
          { cause: error }
        );
      }
      await sleep(Math.min(delayMs, left));
      delayMs = Math.min(delayMs * 2, 250);
    }
  }
}

async function performFetch({
  target,
  name,
  file,
  dir,
  destination,
  version,
  env,
  fetchImpl,
  log,
  run,
  timeoutMs,
  cwd,
}) {
  const deadline =
    typeof timeoutMs === 'number' && timeoutMs > 0
      ? Date.now() + timeoutMs
      : null;
  const budget = cap => {
    if (deadline === null) return cap;
    const left = deadline - Date.now();
    if (left <= 0)
      throw new Error(
        `timed out after ${timeoutMs}ms downloading ${name}@${version}`
      );
    return Math.min(cap, left);
  };

  if (isValidCachedBinary(destination, target.os)) return destination;
  if (existsSync(destination)) {
    rmSync(destination, { recursive: true, force: true });
  }

  mkdirSync(dir, { recursive: true });
  sweepStaleTemps(dir);

  const lockPath = `${destination}.lock`;
  const holdsLock = await acquireDownloadLock(
    lockPath,
    destination,
    target.os,
    deadline,
    name,
    version
  );
  if (!holdsLock) return destination;

  const dispatcher = createProxyDispatcher(env);
  const proxySettings = proxyEnvSettings(env);
  try {
    if (isValidCachedBinary(destination, target.os)) return destination;
    if (existsSync(destination)) {
      rmSync(destination, { recursive: true, force: true });
    }

    const registryUrl = registryFor(name, env, cwd);
    const auth = authForRegistry(registryUrl, env, cwd);
    const metadataUrl = `${registryUrl}${name.replaceAll('/', '%2f')}/${encodeURIComponent(version)}`;
    const safeMetadataUrl = sanitizeUrl(metadataUrl);
    log(
      `octocode: ${name} is not installed; downloading ${name}@${version} from ${safeMetadataUrl}`
    );

    const requestOptions = { auth, dispatcher, proxySettings };
    const metadataResponse = await get(
      fetchImpl,
      metadataUrl,
      budget(METADATA_TIMEOUT_MS),
      requestOptions
    );
    const metadata = await metadataResponse.json();
    const tarballUrl = metadata?.dist?.tarball;
    if (typeof tarballUrl !== 'string') {
      throw new Error(
        `registry metadata for ${safeMetadataUrl} has no tarball`
      );
    }

    const tarballResponse = await get(
      fetchImpl,
      tarballUrl,
      budget(TARBALL_TIMEOUT_MS),
      requestOptions
    );

    const staged = nodePath.join(
      dir,
      `.${file}.${process.pid}.${Date.now()}.${randomBytes(4).toString('hex')}.tmp`
    );
    try {
      await streamTarballToFile({
        response: tarballResponse,
        integrity: metadata.dist.integrity,
        tarballUrl,
        wanted: `package/${file}`,
        stagedPath: staged,
      });
      if (process.platform !== 'win32') {
        chmodSync(staged, 0o755);
      }
      verifyBinaryVersion(staged, version, run);
      try {
        renameSync(staged, destination);
      } catch (error) {
        // A concurrent launch published the same verified binary first.
        if (!isValidCachedBinary(destination, target.os)) throw error;
      }
    } finally {
      rmSync(staged, { force: true });
    }
    return destination;
  } finally {
    rmSync(lockPath, { force: true });
    if (dispatcher?.close) {
      try {
        await dispatcher.close();
      } catch {
        // Ignore dispatcher close errors.
      }
    }
  }
}

/**
 * Path of the cached native binary for `suffix` at `version`, downloading it
 * first when absent. Throws with the reason when any step fails.
 *
 * @param {{ suffix: string, version: string, home: string, env?: NodeJS.ProcessEnv,
 *   fetch?: typeof fetch, log?: (line: string) => void, run?: (bin: string) => string,
 *   timeoutMs?: number, cwd?: string }} options
 * @returns {Promise<string>}
 */
async function fetchNativeBinary({
  suffix,
  version,
  home,
  env = process.env,
  fetch: fetchImpl = fetch,
  log = line => process.stderr.write(`${line}\n`),
  run = versionOutput,
  timeoutMs,
  cwd,
}) {
  const target = PLATFORMS[suffix];
  if (!target) throw new Error(`no platform package for '${suffix}'`);
  const name = platformPackageName(suffix);
  const file = executableName(target.os);
  const dir = nodePath.join(home, 'native', version, suffix);
  const destination = nodePath.join(dir, file);
  if (isValidCachedBinary(destination, target.os)) return destination;

  const existing = inFlight.get(destination);
  if (existing) return existing;

  const promise = performFetch({
    target,
    name,
    file,
    dir,
    destination,
    version,
    env,
    fetchImpl,
    log,
    run,
    timeoutMs,
    cwd,
  });
  inFlight.set(destination, promise);
  try {
    return await promise;
  } finally {
    if (inFlight.get(destination) === promise) inFlight.delete(destination);
  }
}

module.exports = {
  authForRegistry,
  extractTarFile,
  fetchNativeBinary,
  registryFor,
  reportsVersion,
  sameVersion,
  sanitizeUrl,
  verifyBinaryVersion,
  verifyIntegrity,
};
