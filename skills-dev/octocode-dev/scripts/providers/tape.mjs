// The tape: every provider request and its answer, stored once and served from disk after that, so a test, a page
// walk, a token count or an end-to-end run asks GitHub and the registries nothing it has asked before.
//
//   dev tape -- <command...>            run a command on the tape; a request it does not hold is asked once and kept
//   dev tape --offline -- <command...>  the same with no network: a request it does not hold fails the run
//   dev tape --refresh -- <command...>  ask again and replace what the command reads
//   dev tape --shapes [text]            what is stored: each endpoint with the fields its answers carry
//   --log <file>                        one line per request: <recorded|live> <status> <method> <url>
//
// The store is local (.octocode/octocode-dev/tape, gitignored, owner-readable): it holds answers as the provider
// gave them, never a credential. Committed recordings for the Rust mocks are `dev answers:record`'s.
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { githubToken } from '../lib/github-token.mjs';
import { isMainModule } from '../lib/entrypoint.mjs';
import { ROOT } from '../lib/workspaces.mjs';
import { stagedBinary } from '../pin.mjs';
import { startRegistryProxy } from './mock-registry-proxy.mjs';
import { REGISTRY_HOSTS } from './mock-routes-registry.mjs';
import { requestKey, served } from './recorded-answers.mjs';
import { pinnedFiles } from './pinned-files.mjs';
import { EXTRA_HOSTS } from './recorded-plan.mjs';
import { fieldsOf, shapeOf } from './recorded-shape.mjs';

export const TAPE = path.join(ROOT, '.octocode', 'octocode-dev', 'tape');
export const MODES = ['auto', 'offline', 'refresh'];
const GIT_HOSTS = [
  'github.com',
  'codeload.github.com',
  '*.githubusercontent.com',
  '*.blob.core.windows.net',
];
export const HOSTS = [
  ...new Set([
    ...REGISTRY_HOSTS,
    'api.npmjs.org',
    ...EXTRA_HOSTS,
    ...GIT_HOSTS,
  ]),
];
const KEPT_HEADERS = new Set([
  'content-type',
  'link',
  'etag',
  'location',
  'cache-control',
  'last-modified',
  'x-oauth-scopes',
]);
const NOT_FORWARDED = new Set([
  'host',
  'connection',
  'content-length',
  'accept-encoding',
  'proxy-connection',
  'if-none-match',
  'if-modified-since',
  'transfer-encoding',
]);
/** An answer about this moment, not about the request: asked again next time. */
const passing = (status, headers) =>
  status >= 500 ||
  status === 429 ||
  (status === 403 &&
    (headers.get('x-ratelimit-remaining') === '0' ||
      headers.has('retry-after')));

const fileOf = (dir, key) =>
  path.join(
    dir,
    `${createHash('sha256').update(key).digest('hex').slice(0, 32)}.json`
  );
const read = file => {
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return undefined;
  }
};
/** Whole or not at all: several runs share the store. */
function write(dir, file, entry) {
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const part = `${file}.${randomUUID()}`;
  fs.writeFileSync(part, JSON.stringify(entry), { mode: 0o600 });
  fs.renameSync(part, file);
}

/** One request answered from `dir`, else by `ask` (the provider) and then kept. */
export function openTape({ dir = TAPE, mode = 'auto', ask = fetch, log } = {}) {
  if (!MODES.includes(mode))
    throw new Error(`tape mode ${mode}: ${MODES.join(', ')}`);
  const seen = {
    recorded: 0,
    projected: 0,
    live: 0,
    missing: [],
    kept: new Set(),
  };
  // Try batches served to the cold client first. On a fresh replay the
  // larger recording may never have been requested in this process.
  const batches = new Set();
  let indexed = false;
  function* recordings() {
    for (const file of batches) yield read(file);
    if (indexed) return;
    for (const name of fs.existsSync(dir) ? fs.readdirSync(dir) : []) {
      const file = path.join(dir, name);
      if (!name.endsWith('.json') || batches.has(file)) continue;
      const entry = read(file);
      if (entry?.request?.url === 'https://api.github.com/graphql') {
        batches.add(file);
        yield entry;
      }
    }
    indexed = true;
  }
  const running = new Map();
  const note = (from, status, method, url) => {
    seen[from] += 1;
    if (log) fs.appendFileSync(log, `${from} ${status} ${method} ${url}\n`);
  };
  const live = async (file, request, { headers, bytes }) => {
    const forwarded = Object.fromEntries(
      Object.entries(headers).filter(
        ([name]) => !NOT_FORWARDED.has(name.toLowerCase())
      )
    );
    const response = await ask(request.url, {
      method: request.method,
      headers: { ...forwarded, 'accept-encoding': 'identity' },
      ...(bytes?.length && { body: bytes }),
      redirect: 'manual',
      signal: AbortSignal.timeout(120_000),
    });
    const raw = Buffer.from(await response.arrayBuffer());
    const entry = {
      request,
      recordedAt: new Date().toISOString(),
      status: response.status,
      headers: [...response.headers].filter(([name]) => KEPT_HEADERS.has(name)),
    };
    // Bytes that do not survive text stay bytes; JSON stays the provider's own text, so its length is the wire's.
    const text = raw.toString('utf8');
    if (Buffer.from(text, 'utf8').equals(raw)) entry.text = text;
    else entry.base64 = raw.toString('base64');
    const credential = /^(?:token|bearer)\s+(\S+)$/i.exec(
      headers.authorization ?? ''
    )?.[1];
    const holdsCredential = credential && raw.includes(credential);
    if (!passing(response.status, response.headers) && !holdsCredential) {
      write(dir, file, entry);
      seen.kept.add(file);
    }
    return entry;
  };
  const answer = async (req, url, sent, bytes) => {
    const json = /json/.test(req.headers['content-type'] ?? '');
    const request = {
      method: req.method,
      url: url.href,
      ...(req.headers.accept && { accept: req.headers.accept }),
      // What an anonymous caller is told is not what a signed-in one is: part of the identity, never the credential.
      ...(req.headers.authorization && { signedIn: true }),
      ...(sent &&
        (json
          ? { body: sent }
          : { digest: createHash('sha256').update(bytes).digest('hex') })),
    };
    const key = `${requestKey(request)}${request.signedIn ? ' signed-in' : ''}${request.digest ?? ''}`;
    const file = fileOf(dir, key);
    const stored =
      mode === 'refresh' && !seen.kept.has(file) ? undefined : read(file);
    let entry = stored;
    if (mode === 'offline') {
      if (stored && request.url === 'https://api.github.com/graphql')
        batches.add(file);
      if (!stored) {
        entry = pinnedFiles(request, recordings);
        if (entry) seen.projected += 1;
      }
    }
    if (!entry && mode === 'offline') {
      seen.missing.push(`${req.method} ${url.href}`);
      if (log)
        fs.appendFileSync(log, `missing 502 ${req.method} ${url.href}\n`);
      return {
        status: 502,
        body: { message: 'Not on the tape: run once without --offline' },
      };
    }
    if (!entry) {
      // Two callers asking the same thing at once ask the provider once.
      if (!running.has(file))
        running.set(
          file,
          live(file, request, { headers: req.headers, bytes }).finally(() =>
            running.delete(file)
          )
        );
      try {
        entry = await running.get(file);
      } catch (error) {
        return { status: 502, body: { message: error.message } };
      }
    }
    note(
      stored || mode === 'offline' ? 'recorded' : 'live',
      entry.status,
      req.method,
      url.href
    );
    const etag = entry.headers.find(([name]) => name === 'etag')?.[1];
    if (etag && req.headers['if-none-match'] === etag)
      return { status: 304, headers: { etag }, body: '' };
    const reply = served({
      status: entry.status,
      headers: entry.headers,
      ...(entry.base64 === undefined
        ? { body: entry.text }
        : { base64: entry.base64 }),
    });
    return {
      ...reply,
      body:
        typeof reply.body === 'string' ? Buffer.from(reply.body) : reply.body,
    };
  };
  return { answer, seen };
}

/** `fetch`, on the tape `OCTOCODE_TAPE` names; plain `fetch` with none. For a check's own look at the provider. */
export async function tapedFetch(
  url,
  init = {},
  { mode = process.env.OCTOCODE_TAPE, dir = TAPE, ask = fetch } = {}
) {
  if (!mode) return ask(url, init);
  const headers = Object.fromEntries(new Headers(init.headers).entries());
  const bytes =
    init.body === undefined ? Buffer.alloc(0) : Buffer.from(init.body);
  const reply = await openTape({ dir, mode, ask }).answer(
    { method: init.method ?? 'GET', headers },
    new URL(url),
    bytes.toString(),
    bytes
  );
  return new Response([204, 304].includes(reply.status) ? null : reply.body, {
    status: reply.status,
    headers: reply.headers,
  });
}

/** `spawnSync(command, args)` whose result is kept the same way: `gh api` as a check's ground truth. */
export function tapedCommand(
  command,
  args,
  { mode = process.env.OCTOCODE_TAPE, dir = TAPE, run = spawnSync } = {}
) {
  const live = () =>
    run(command, args, { encoding: 'utf8', maxBuffer: 2 ** 28 });
  if (!mode) return live();
  const file = fileOf(dir, `command ${JSON.stringify([command, ...args])}`);
  const stored = mode === 'refresh' ? undefined : read(file);
  if (stored) return stored.result;
  if (mode === 'offline')
    return {
      status: 1,
      stdout: '',
      stderr: `not on the tape: ${command} ${args.join(' ')}`,
    };
  const { status, stdout, stderr } = live();
  const result = { status, stdout, stderr };
  if (!/rate limit|HTTP 5\d\d|error connecting|timed? ?out/i.test(stderr ?? ''))
    write(dir, file, {
      command: [command, ...args],
      recordedAt: new Date().toISOString(),
      result,
    });
  return result;
}

/**
 * The settings that put a process on `tape`, and what ends them. The signed-in token is passed on, so a live miss is
 * asked as the developer would ask it; with none (or offline), a placeholder keeps the request's signed-in identity.
 */
export async function tapeEnvironment(
  tape,
  { tmp, mode, token = mode === 'offline' ? undefined : githubToken() }
) {
  const proxy = await startRegistryProxy(tmp, {
    hosts: HOSTS,
    answer: tape.answer,
  });
  return {
    env: {
      OCTOCODE_TAPE: mode,
      GITHUB_API_URL: 'https://api.github.com',
      GITHUB_TOKEN: token ?? 'placeholder-for-recorded-answers',
      HTTPS_PROXY: proxy.proxyUrl,
      https_proxy: proxy.proxyUrl,
      SSL_CERT_FILE: proxy.caFile,
      SSL_CERT_DIR: '',
      GIT_SSL_CAINFO: proxy.caFile,
      NO_PROXY: '127.0.0.1,localhost,::1',
      no_proxy: '127.0.0.1,localhost,::1',
    },
    denied: proxy.denied,
    close: proxy.close,
  };
}

/**
 * The tape in its own process, for a caller that blocks on the commands it runs (`spawnSync`) and so could not answer
 * them itself: the settings to run them with, and `close()`, which resolves to what was asked.
 */
export async function serveTape({ tmp, mode }) {
  const child = spawn(
    process.execPath,
    [fileURLToPath(import.meta.url), '--serve', mode, tmp],
    { stdio: ['pipe', 'pipe', 'inherit'] }
  );
  const lines = createInterface({ input: child.stdout })[
    Symbol.asyncIterator
  ]();
  const said = async () => {
    const { value, done } = await lines.next();
    if (done) throw new Error('the tape server ended before it answered');
    return JSON.parse(value);
  };
  const env = await said();
  return {
    env,
    close: () => {
      child.stdin.end();
      return said();
    },
  };
}

/** One line a person reads after a run. */
export const tapeSummary = ({ recorded, projected, live, missing }) =>
  `tape: ${recorded} answers from disk${projected ? ` (${projected} pinned subsets)` : ''}, ${live} asked live${missing.length ? `, ${missing.length} not on the tape:\n  ${[...new Set(missing)].join('\n  ')}` : ''}`;

/** A request's endpoint: names, numbers, ids and refs as placeholders. */
export function endpointOf({ method, url, body }) {
  const { hostname, pathname } = new URL(url);
  if (pathname === '/graphql') {
    const query = (() => {
      try {
        return JSON.parse(body).query;
      } catch {
        return '';
      }
    })();
    return `${method} ${hostname}/graphql {${[...new Set(query.match(/\b(?:repository|search|object|blame|history|rateLimit|pullRequest|issue)\b/g) ?? [])].join(' ')}}`;
  }
  const parts = pathname.split('/').filter(Boolean);
  const named = parts.map((part, at) => {
    if (hostname === 'api.github.com' && parts[0] === 'repos') {
      if (at === 1) return '{owner}';
      if (at === 2) return '{repo}';
      if (
        at === 4 &&
        !/^(?:runs|jobs|workflows|trees|blobs|commits|tags|ref|refs|matching-refs|latest|code-scanning)$/.test(
          part
        )
      )
        return /^\d+$/.test(part) ? '{number}' : '{name}';
      if (
        at > 4 &&
        ['contents', 'compare', 'commits', 'branches'].includes(parts[3]) &&
        !/^(?:pulls|status|check-runs)$/.test(part)
      )
        return '{…}';
    }
    return /^\d+$/.test(part)
      ? '{number}'
      : /^[0-9a-f]{7,40}(?::|$)/.test(part)
        ? '{sha}'
        : part;
  });
  return `${method} ${hostname}/${named.filter((part, at) => part !== '{…}' || named[at - 1] !== '{…}').join('/')}`;
}

/** Every stored endpoint with its statuses and the fields its answers carry, so a mock is written from what is real. */
export function tapeShapes({ dir = TAPE, matching = '' } = {}) {
  const endpoints = new Map();
  for (const name of fs.existsSync(dir) ? fs.readdirSync(dir) : []) {
    const entry = name.endsWith('.json')
      ? read(path.join(dir, name))
      : undefined;
    if (!entry?.request) continue;
    const endpoint = endpointOf(entry.request);
    if (!endpoint.includes(matching)) continue;
    const row =
      endpoints.get(endpoint) ??
      endpoints
        .set(endpoint, {
          endpoint,
          answers: 0,
          statuses: new Set(),
          fields: {},
          example: entry.request.url,
        })
        .get(endpoint);
    row.answers += 1;
    row.statuses.add(entry.status);
    let body;
    try {
      body = JSON.parse(entry.text);
    } catch {
      continue;
    }
    const fields = fieldsOf({ body });
    if (entry.status < 300 && fields)
      for (const [field, types] of shapeOf(fields))
        row.fields[field] = [
          ...new Set([...(row.fields[field] ?? []), ...types]),
        ].toSorted();
  }
  return [...endpoints.values()]
    .map(row => ({ ...row, statuses: [...row.statuses].toSorted() }))
    .toSorted((a, b) => a.endpoint.localeCompare(b.endpoint));
}

async function serve(mode, tmp) {
  const tape = openTape({ mode });
  const taped = await tapeEnvironment(tape, { tmp, mode });
  console.log(JSON.stringify(taped.env));
  process.stdin.resume();
  await new Promise(resolve => process.stdin.on('end', resolve));
  await taped.close();
  const { recorded, projected, live, missing } = tape.seen;
  console.log(
    JSON.stringify({
      recorded,
      projected,
      live,
      missing,
      denied: [...new Set(taped.denied)],
    })
  );
  return 0;
}

async function main(argv) {
  if (argv[0] === '--serve') return serve(argv[1], argv[2]);
  const split = argv.indexOf('--');
  const own = split < 0 ? argv : argv.slice(0, split);
  const command = split < 0 ? [] : argv.slice(split + 1);
  if (own.includes('--shapes')) {
    const matching = own.filter(arg => !arg.startsWith('--')).join(' ');
    const rows = tapeShapes({ matching });
    for (const row of rows) {
      console.log(
        `${row.endpoint}  (${row.answers} stored; ${row.statuses.join(', ')})`
      );
      if (matching)
        for (const [field, types] of Object.entries(row.fields))
          console.log(`  ${field}: ${types.join(' | ')}`);
    }
    console.log(
      `${rows.length} endpoints in ${path.relative(ROOT, TAPE)}${matching ? '' : '; name one to see its fields'}`
    );
    return 0;
  }
  const mode = own.includes('--offline')
    ? 'offline'
    : own.includes('--refresh')
      ? 'refresh'
      : 'auto';
  const log = own.includes('--log')
    ? path.resolve(own[own.indexOf('--log') + 1])
    : undefined;
  if (!command.length)
    return (
      console.error(
        'Usage: dev tape [--offline|--refresh] [--log <file>] -- <command...> | dev tape --shapes [text]'
      ),
      2
    );
  const runs = path.join(ROOT, '.octocode', 'tmp', 'tape');
  fs.mkdirSync(runs, { recursive: true });
  const tmp = fs.mkdtempSync(path.join(runs, 'run-'));
  const tape = openTape({ mode, log });
  const taped = await tapeEnvironment(tape, { tmp, mode });
  // A fresh home: an answer cached by an earlier run is not an answer this binary asked for.
  const env = {
    ...process.env,
    TMPDIR: tmp,
    OCTOCODE_HOME: path.join(tmp, 'home'),
    ...taped.env,
  };
  try {
    const status = await new Promise((resolve, reject) => {
      const child = spawn(command[0], command.slice(1), {
        cwd: process.cwd(),
        env,
        stdio: 'inherit',
      });
      child.on('error', reject);
      child.on('close', code => resolve(code ?? 1));
    });
    console.error(tapeSummary(tape.seen));
    if (taped.denied.length)
      console.error(
        `tape: hosts it does not serve: ${[...new Set(taped.denied)].join(', ')}`
      );
    return status || (tape.seen.missing.length ? 1 : 0);
  } finally {
    // The CLI's warm server outlives its calls; its own command drains it.
    const bin = stagedBinary();
    if (fs.existsSync(bin))
      spawnSync(bin, ['cache', 'clear', '--json'], { env, stdio: 'ignore' });
    await taped.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

if (isMainModule(import.meta.url))
  process.exitCode = await main(process.argv.slice(2));
