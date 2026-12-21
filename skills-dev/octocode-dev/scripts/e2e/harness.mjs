// The end-to-end run's moving parts: a hermetic environment under .octocode/tmp/e2e/<run>/, one MCP session on the
// binary under test (the bare binary on a pipe), the CLI on the same binary for every call, parity between the two,
// the continuation walker (../walk.mjs) bound to the run's environment, and a ledger of every call and check.
import { execFile, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { isDeepStrictEqual, promisify } from 'node:util';
import { directToolOutputSchema } from '@octocodeai/config/schema';
import { evidence } from './mcp-evidence.mjs';
import { isDisplayNext, walk } from '../walk.mjs';
import { ROOT } from '../lib/workspaces.mjs';

/** Fields that differ by surface, run or clock, never by evidence: removed before CLI and MCP are compared. */
export const VOLATILE =
  /^(elapsedMs|tookMs|observedAt|clientWaits|expiresAt|reused|clonedAt)$/;

/** `value` without its volatile fields, at any depth. */
export function normalized(value) {
  if (Array.isArray(value)) return value.map(normalized);
  if (!value || typeof value !== 'object') return value;
  return Object.fromEntries(
    Object.entries(value)
      .filter(([key]) => !VOLATILE.test(key))
      .map(([key, inner]) => [
        key,
        key === 'cursor' && typeof inner === 'string' && inner.length
          ? '<opaque>'
          : normalized(inner),
      ])
  );
}

/** The JSON paths where `a` and `b` differ, at most `limit`, each with both values. */
export function differences(a, b, at = '', out = [], limit = 8) {
  if (out.length >= limit) return out;
  const object = value => value && typeof value === 'object';
  if (!object(a) || !object(b) || Array.isArray(a) !== Array.isArray(b)) {
    if (JSON.stringify(a) !== JSON.stringify(b))
      out.push(
        `${at || '.'}: ${JSON.stringify(a)?.slice(0, 120)} ≠ ${JSON.stringify(b)?.slice(0, 120)}`
      );
    return out;
  }
  for (const key of new Set([...Object.keys(a), ...Object.keys(b)]))
    differences(a[key], b[key], `${at}.${key}`, out, limit);
  return out;
}

/** The first row's data of a reply (or the reply itself when it is a top-level refusal). */
export const data = reply =>
  reply?.data ?? reply?.results?.[0]?.data ?? reply?.results?.[0] ?? reply;
/** Every row's data. */
export const rows = reply => (reply?.results ?? []).map(row => row.data ?? row);
/** A reply's error text at either level, or undefined. */
export const errorOf = reply => reply?.error ?? data(reply)?.error;

/** The copyable requests in a rejection. An explanation alone can be safer. */
export const suggestedQueries = reply =>
  (data(reply)?.details ?? []).flatMap(line =>
    typeof line === 'string' && line.startsWith('Example: ')
      ? JSON.parse(line.slice('Example: '.length)).queries
      : []
  );

/** Every warning a reply carries: top level and each row. */
export const warningsOf = reply => [
  ...(reply?.warnings ?? []),
  ...rows(reply).flatMap(row => row?.warnings ?? []),
];

/** Compare the complete row contracts. MCP places references at the
 * request root and can inherit required row fields from a shared scope. */
export function querySchemaDifferences(cli, input) {
  const fields = input.properties;
  const row = fields?.queries?.items;
  if (!row || !cli) return ['missing query schema'];
  const expected = { ...cli };
  if (cli.required) {
    const required = cli.required.filter(key => !Object.hasOwn(fields, key));
    if (required.length) expected.required = required;
    else delete expected.required;
  }
  const actual = { ...row };
  if (input.$defs) actual.$defs = input.$defs;
  const diff = differences(expected, actual);
  for (const [key, field] of Object.entries(fields)) {
    const local = cli.properties?.[key];
    if (!local) continue;
    // Repeated scope fields may omit the description already on the row.
    const shape = schema =>
      Object.fromEntries(
        Object.entries(schema).filter(([name]) => name !== 'description')
      );
    differences(shape(local), shape(field), `shared.${key}`, diff);
  }
  return diff;
}

/** Values of `operation` and `view` a tool's input schema names, found at any depth. */
export function selectorValues(schema) {
  const found = { operation: new Set(), view: new Set() };
  const visit = (node, key) => {
    if (Array.isArray(node)) return node.forEach(item => visit(item, key));
    if (!node || typeof node !== 'object') return;
    if (key in found) {
      for (const value of node.enum ?? []) found[key].add(value);
      if (typeof node.const === 'string') found[key].add(node.const);
    }
    for (const [name, inner] of Object.entries(node)) {
      if (name === 'properties' && inner && typeof inner === 'object')
        for (const [field, sub] of Object.entries(inner))
          visit(sub, field in found ? field : undefined);
      else
        visit(
          inner,
          ['anyOf', 'oneOf', 'allOf', 'items'].includes(name) ? key : undefined
        );
    }
  };
  visit(schema);
  return {
    operation: [...found.operation].sort(),
    view: [...found.view].sort(),
  };
}

/** Values of `operation` and `view` a call input sends. */
export function sentSelectors(input) {
  const sent = { operation: new Set(), view: new Set() };
  for (const query of Array.isArray(input?.queries) ? input.queries : [])
    for (const key of ['operation', 'view'])
      if (typeof query?.[key] === 'string') sent[key].add(query[key]);
  return sent;
}

/** The environment of a run: nothing from the caller's Octocode or GitHub settings unless passed in `extra`. */
export function environment({ home, work, tmp, extra = {} }) {
  const keep = [
    'HOME',
    'USER',
    'LOGNAME',
    'LANG',
    'LC_ALL',
    'SHELL',
    'RUSTUP_HOME',
    'CARGO_HOME',
    'GOPATH',
    'GOMODCACHE',
    'GOCACHE',
  ];
  const base = Object.fromEntries(
    keep
      .filter(name => process.env[name] !== undefined)
      .map(name => [name, process.env[name]])
  );
  return {
    ...base,
    PATH: [
      path.join(ROOT, 'node_modules', '.bin'),
      path.dirname(process.execPath),
      process.env.PATH,
    ].join(path.delimiter),
    TMPDIR: tmp,
    OCTOCODE_HOME: home,
    WORKSPACE_ROOT: work,
    OCTOCODE_ENABLE_LOCAL: 'true',
    ...(process.env.OCTOCODE_LANE
      ? { OCTOCODE_LANE: process.env.OCTOCODE_LANE }
      : {}),
    ...extra,
  };
}

// Whitespace outside strings only. Re-serializing would rewrite numeric
// spellings and escapes. The caller parses the JSON independently.
export function compactJson(text) {
  if (!text) return false;
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted && c === '\\') i++;
    else if (c === '"') quoted = !quoted;
    else if (!quoted && ' \t\r\n'.includes(c)) return false;
  }
  return !quoted;
}

/** One MCP session on `bin`: request(method, params) → message; close() → whether it exited by itself. */
export async function mcpSession(bin, { env, cwd, timeoutMs = 300_000 }) {
  const child = spawn(bin, [], { cwd, env, stdio: ['pipe', 'pipe', 'pipe'] });
  let buffer = '';
  let id = 0;
  let stderr = '';
  const waiting = new Map();
  child.stderr.on('data', chunk => (stderr += chunk));
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', chunk => {
    buffer += chunk;
    for (let at; (at = buffer.indexOf('\n')) >= 0;) {
      const line = buffer.slice(0, at);
      buffer = buffer.slice(at + 1);
      if (!line.trim()) continue;
      const message = JSON.parse(line);
      if (message.id != null && waiting.has(message.id)) {
        waiting.get(message.id)(message);
        waiting.delete(message.id);
      }
    }
  });
  const request = (method, params) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      const timer = setTimeout(() => {
        waiting.delete(n);
        reject(new Error(`MCP ${method} gave no answer in ${timeoutMs} ms`));
      }, timeoutMs);
      waiting.set(n, message => {
        clearTimeout(timer);
        if (method === 'tools/call' && message.result) {
          const { content, structuredContent } = message.result;
          if (
            content?.length !== 1 ||
            structuredContent !== undefined ||
            !compactJson(content[0].text)
          )
            return reject(
              new Error(`${params.name}: expected a single compact JSON reply`)
            );
        }
        resolve(message);
      });
      child.stdin.write(
        `${JSON.stringify({ jsonrpc: '2.0', id: n, method, params })}\n`
      );
    });
  const init = await request('initialize', {
    protocolVersion: '2025-06-18',
    capabilities: {},
    clientInfo: { name: 'octocode-e2e', version: '1' },
  });
  child.stdin.write(
    `${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`
  );
  const close = () =>
    new Promise(resolve => {
      if (child.exitCode !== null) return resolve(true);
      const timer = setTimeout(() => {
        child.kill('SIGTERM');
        resolve(false);
      }, 15_000);
      child.on('exit', () => {
        clearTimeout(timer);
        resolve(true);
      });
      child.stdin.end();
    });
  return { request, init, close, pid: child.pid, stderr: () => stderr };
}

/** The SHA-256 of a file, hex. */
export const sha256 = file =>
  createHash('sha256').update(fs.readFileSync(file)).digest('hex');

/** Exit 1 is a valid empty result. A failed process cannot pass by
 * printing a success body, or a refusal by exiting successfully. */
export function exitMatches({ status, reply }) {
  const results = reply?.results ?? [];
  const failures = [reply, ...results.map(row => row.data)].filter(
    row => row?.errorCode || row?.error
  );
  if (failures.length)
    return failures.some(
      row =>
        ({
          correctInput: 2,
          refused: 4,
          unservable: 5,
          restart: 6,
          transient: 7,
        })[row.errorClass] === status
    );
  if (!results.length) return false;
  const empty = results.every(row =>
    ['empty', 'outOfRange'].includes(row.status)
  );
  return status === (empty ? 1 : 0);
}

/** A display-page cursor belongs to one tool and client. Stop on a loop
 * before fetching another page, even when a fresh token masks a stall. */
export function continuation(tool, label = tool) {
  const cursors = new Set();
  const pages = new Set();
  return (reply, request) => {
    if (request.cursor) cursors.add(request.cursor);
    if (reply.next == null) return undefined;
    const { input } = reply.next;
    if (!isDisplayNext(tool, reply.next))
      throw new Error(`${label}: invalid next`);
    if (cursors.has(input.cursor)) throw new Error(`${label}: repeated cursor`);
    if (!reply.results?.length)
      throw new Error(`${label}: empty page with next`);
    const digest = createHash('sha256')
      .update(JSON.stringify(normalized(reply.results)))
      .digest('hex');
    if (pages.has(digest)) throw new Error(`${label}: repeated page`);
    pages.add(digest);
    return input;
  };
}

/**
 * A run: the binary, its environment and MCP session, and the ledger. Cases call `call`, `pages`,
 * `check` and `unverified` while `current` names the case they belong to.
 */
export class Run {
  constructor({ bin, env, lspCliEnv = env, cwd, mcp, tools }) {
    Object.assign(this, { bin, env, lspCliEnv, cwd, mcp, tools });
    this.cases = [];
    this.current = undefined;
    this.sent = new Map();
    this.cliCursors = new Map();
    this.schemas = new Map();
  }

  /** Share case reporting and coverage, never another client's cursors. */
  inSession(mcp, settings) {
    const client = new Run({
      bin: this.bin,
      cwd: this.cwd,
      tools: this.tools,
      ...settings,
      mcp,
    });
    client.current = this.current;
    client.sent = this.sent;
    return client;
  }

  /** Runs `fn` as the case `tool`/`id`; a throw fails the case with its message. */
  async case(tool, id, fn) {
    const entry = {
      tool,
      id,
      calls: [],
      checks: {},
      unverified: [],
      started: performance.now(),
    };
    this.cases.push(entry);
    this.current = entry;
    try {
      await fn(this);
      if (!Object.keys(entry.checks).length && !entry.unverified.length)
        throw new Error('Case completed without a check');
    } catch (error) {
      entry.checks['case ran to its end'] = {
        ok: false,
        evidence: String(error?.stack ?? error).slice(0, 1500),
      };
    }
    entry.ms = Math.round(performance.now() - entry.started);
    delete entry.started;
    this.current = undefined;
  }

  record(tool, input, reply) {
    const queries = [];
    for (const row of reply?.results ?? []) {
      const query = input.queries?.[row.index];
      if (query && row.data && row.status !== 'error' && !row.data.errorCode)
        queries.push(query);
    }
    if (!queries.length) return;
    const sent = sentSelectors({ queries });
    const held = this.sent.get(tool) ?? {
      operation: new Set(),
      view: new Set(),
    };
    for (const key of ['operation', 'view'])
      for (const value of sent[key]) held[key].add(value);
    this.sent.set(tool, held);
  }

  /** The CLI's reply to one call, parsed, with its exit status. */
  cli(tool, input, { env = this.env, allPages = false } = {}) {
    const args = [tool, JSON.stringify(input), '--json'];
    if (allPages) args.push('--all-pages');
    const ran = spawnSync(this.bin, args, {
      cwd: this.cwd,
      env,
      encoding: 'utf8',
      maxBuffer: 2 ** 30,
      timeout: 600_000,
    });
    let reply;
    try {
      reply = JSON.parse(ran.stdout);
    } catch {
      reply = { unparsed: (ran.stdout + ran.stderr).slice(0, 2000) };
    }
    if (ran.stdout && !compactJson(ran.stdout.replace(/\r?\n$/, '')))
      throw new Error(`${tool}: CLI --json includes padding`);
    return { reply, status: ran.status };
  }

  /** A loopback provider runs on this event loop. Only successful requests
   * use it, so a CLI failure rejects the case. */
  async asyncCli(tool, input, options = { cwd: this.cwd, env: this.env }) {
    const { stdout } = await promisify(execFile)(
      this.bin,
      [tool, JSON.stringify(input), '--json'],
      options
    );
    if (!compactJson(stdout.replace(/\r?\n$/, '')))
      throw new Error(`${tool}: CLI --json includes padding`);
    return { status: 0, reply: JSON.parse(stdout) };
  }

  /** Replay native JSON through Core before normalizing CLI/MCP differences. */
  checkOutput(tool, reply) {
    const parsed = directToolOutputSchema(tool).safeParse(reply);
    this.check(
      `Core accepts the serialized ${tool} reply unchanged`,
      parsed.success && isDeepStrictEqual(parsed.data, reply),
      parsed.success ? 'Core rewrote the reply' : parsed.error.issues
    );
  }

  /** One call on MCP and on the CLI; the MCP reply, parsed. A parity difference fails the case. */
  async call(tool, input, { label, onCli, invokeCli } = {}) {
    const started = performance.now();
    const message = await this.mcp.request('tools/call', {
      name: tool,
      arguments: input,
    });
    const mcpMs = Math.round(performance.now() - started);
    const text =
      message.result?.content?.[0]?.text ??
      JSON.stringify(message.error ?? message);
    let reply;
    try {
      reply = JSON.parse(text);
    } catch {
      reply = { unparsed: text.slice(0, 2000) };
    }
    if (message.result) reply = evidence(tool, reply, input);
    // Protocol errors are outside the tool output contract.
    if (
      message.result &&
      (!message.result.isError || Array.isArray(reply?.results))
    )
      this.checkOutput(tool, reply);
    const entry = {
      label,
      tool,
      input,
      mcpMs,
      chars: text.length,
      isError: message.result?.isError === true,
      reply,
    };
    const t = performance.now();
    // Translate only the token: leaving sibling fields intact makes both
    // clients exercise the same invalid or repaired request.
    const pair = input.cursor && this.cliCursors.get(tool)?.get(input.cursor);
    const cliInput = pair ? { ...input, cursor: pair.cursor } : input;
    const ran = invokeCli
      ? await invokeCli(tool, cliInput)
      : this.cli(tool, cliInput, {
          env: tool === 'lspSearch' ? this.lspCliEnv : this.env,
        });
    onCli?.(ran, cliInput);
    entry.cliMs = Math.round(performance.now() - t);
    entry.cliStatus = ran.status;
    const diff = differences(normalized(ran.reply), normalized(reply));
    if (!exitMatches(ran)) diff.push(`unexpected CLI exit ${ran.status}`);
    // MCP reports an error when every row failed. CLI exit codes also
    // surface individual failures in an otherwise successful batch.
    if (
      reply.results?.length &&
      entry.isError !== reply.results.every(row => row.status === 'error')
    )
      diff.push(`unexpected MCP isError ${entry.isError}`);
    entry.parity = diff.length ? diff : true;
    if (diff.length) this.check(`CLI = MCP for ${label ?? tool}`, false, diff);
    else if (message.result) {
      const original = input.cursor ? pair?.original : input;
      this.pairCursors(reply, ran.reply, reply.next, original);
      if (original) this.record(tool, original, reply);
    }
    this.current.calls.push(entry);
    return reply;
  }

  // Cursors are opaque and scoped to their issuing client. This includes
  // branches such as next.log and next.files, which start their own walks.
  pairCursors(mcp, cli, display, original) {
    if (!mcp || typeof mcp !== 'object') return;
    if (
      typeof mcp.input?.cursor === 'string' &&
      mcp.tool &&
      typeof cli?.input?.cursor === 'string'
    ) {
      const tokens = this.cliCursors.get(mcp.tool) ?? new Map();
      // Only display pages share the query indexes of the opening batch.
      // A branch (next.log, next.files, etc.) starts a separate walk.
      tokens.set(mcp.input.cursor, {
        cursor: cli.input.cursor,
        original: mcp === display ? original : undefined,
      });
      this.cliCursors.set(mcp.tool, tokens);
    }
    for (const [key, value] of Object.entries(mcp))
      this.pairCursors(value, cli?.[key], display, original);
  }

  /** Walk both surfaces once. Replay the same CLI answers through dev walk
   * so reconstruction and parity are checked against one observation. */
  async pages(tool, input, { label = tool } = {}) {
    const out = [];
    const answers = [];
    const resumeMcp = continuation(tool, label + ' MCP');
    const resumeCli = continuation(tool, label + ' CLI');
    let next = input;
    while (next) {
      const reply = await this.call(tool, next, {
        label: `${label} page ${out.length + 1}`,
        onCli: (ran, request) => answers.push({ ...ran, request }),
      });
      out.push(reply);
      const cli = answers.at(-1);
      if (this.current.calls.at(-1).parity !== true) return out;
      resumeCli(cli.reply, cli.request);
      next = resumeMcp(reply, next);
    }
    const schema = () => {
      if (!this.schemas.has(tool)) {
        const ran = spawnSync(
          this.bin,
          ['schema', tool, '--view', 'output', '--json'],
          {
            cwd: this.cwd,
            env: this.env,
            encoding: 'utf8',
            maxBuffer: 2 ** 28,
          }
        );
        if (ran.status !== 0) throw new Error(ran.stderr || 'schema failed');
        this.schemas.set(tool, JSON.parse(ran.stdout));
      }
      return this.schemas.get(tool);
    };
    let position = 0;
    const result = walk({
      tool,
      input: answers[0].request,
      schema,
      run: ([name, json]) => {
        const answer = answers[position++];
        if (
          name !== tool ||
          !isDeepStrictEqual(answer?.request, JSON.parse(json))
        )
          throw new Error(`${label}: CLI walk requested a different page`);
        return { status: answer.status, stdout: JSON.stringify(answer.reply) };
      },
    });
    this.check(
      `${label}: continuation contract`,
      position === answers.length && !result.violations.length,
      result.violations.slice(0, 5)
    );
    return out;
  }

  check(name, ok, evidence) {
    const key = this.current.checks[name]
      ? `${name} #${Object.keys(this.current.checks).length + 1}`
      : name;
    this.current.checks[key] = ok
      ? { ok: true }
      : {
          ok: false,
          evidence:
            typeof evidence === 'string'
              ? evidence.slice(0, 1500)
              : JSON.stringify(evidence)?.slice(0, 1500),
        };
    return Boolean(ok);
  }

  /** A check this machine cannot run (a missing server, token or key): never a pass. */
  unverified(name, why) {
    this.current.unverified.push({ name, why });
  }
}

/** A fresh run directory under .octocode/tmp/e2e/: home, work and tmp inside it. */
export function runDirectory(
  name = new Date().toISOString().replace(/[:.]/g, '-')
) {
  const dir = path.join(ROOT, '.octocode', 'tmp', 'e2e', name);
  for (const part of ['home', 'work', 'tmp'])
    fs.mkdirSync(path.join(dir, part), { recursive: true });
  return {
    dir,
    home: path.join(dir, 'home'),
    work: path.join(dir, 'work'),
    tmp: path.join(dir, 'tmp'),
  };
}

// Cases may hand a search result to a different tool. Count successful
// replies by the actual tool, once per pair, including CLI-only graph calls.
// A cursor inherits its originating budget, so it is never a default start.
function paginationSummary(cases) {
  const stats = new Map();
  for (const { calls } of cases)
    for (const call of calls) {
      if (
        (call.parity !== true && call.channel !== 'cli') ||
        call.isError ||
        !call.reply?.results?.some(
          row => row.status !== 'error' && !row.data?.errorCode
        )
      )
        continue;
      const { tool, input, reply } = call;
      const row = stats.get(tool) ?? {
        defaultStarts: 0,
        defaultPaged: 0,
        explicitStarts: 0,
        cursorCalls: 0,
        maxDefaultStartChars: 0,
      };
      if (input.cursor) row.cursorCalls += 1;
      else if (input.responseChars !== undefined) row.explicitStarts += 1;
      else {
        row.defaultStarts += 1;
        if (isDisplayNext(tool, reply.next)) row.defaultPaged += 1;
        row.maxDefaultStartChars = Math.max(
          row.maxDefaultStartChars,
          call.chars ?? JSON.stringify(reply).length
        );
      }
      stats.set(tool, row);
    }
  return Object.fromEntries(stats);
}

/** The pass/fail summary of a run's cases. */
export function summarize(cases) {
  const byTool = new Map();
  for (const entry of cases) {
    const checks = Object.values(entry.checks);
    const row = byTool.get(entry.tool) ?? {
      tool: entry.tool,
      cases: 0,
      checks: 0,
      failed: 0,
      unverified: 0,
      calls: 0,
    };
    row.cases += 1;
    row.checks += checks.length;
    row.failed += checks.filter(check => !check.ok).length;
    row.unverified += entry.unverified.length;
    row.calls += entry.calls.length;
    byTool.set(entry.tool, row);
  }
  const rowsOut = [...byTool.values()];
  return {
    rows: rowsOut,
    pagination: paginationSummary(cases),
    failed: rowsOut.reduce((n, row) => n + row.failed, 0),
    unverified: rowsOut.reduce((n, row) => n + row.unverified, 0),
  };
}
