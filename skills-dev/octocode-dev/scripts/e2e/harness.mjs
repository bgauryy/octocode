// The end-to-end run's moving parts: a hermetic environment under .octocode/tmp/e2e/<run>/, one MCP session on the
// binary under test (the bare binary on a pipe), the CLI on the same binary for every call, parity between the two,
// the continuation walker (../walk.mjs) bound to the run's environment, and a ledger of every call and check.
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { isDeepStrictEqual } from 'node:util';
import { directToolOutputSchema } from '@octocodeai/config/schema';
import { evidence } from './mcp-evidence.mjs';
import { walk } from '../walk.mjs';
import { ROOT } from '../lib/workspaces.mjs';

/** Fields that differ by surface, run or clock, never by evidence: removed before CLI and MCP are compared. */
export const VOLATILE =
  /cursor|elapsed|duration|timing|tookMs|cache|observedAt|clientWaits|rateLimit|expiresAt|reused|clonedAt/i;

/** `value` without its volatile fields, at any depth. */
export function normalized(value) {
  if (Array.isArray(value)) return value.map(normalized);
  if (!value || typeof value !== 'object') return value;
  return Object.fromEntries(
    Object.entries(value)
      .filter(([key]) => !VOLATILE.test(key))
      .map(([key, inner]) => [key, normalized(inner)])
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

/** Every warning a reply carries: top level and each row. */
export const warningsOf = reply => [
  ...(reply?.warnings ?? []),
  ...rows(reply).flatMap(row => row?.warnings ?? []),
];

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

/** One MCP session on `bin`: request(method, params) → message; close() → whether it exited by itself. */
export async function mcpSession(bin, { env, cwd, timeoutMs = 300_000 }) {
  const child = spawn(bin, [], { cwd, env, stdio: ['pipe', 'pipe', 'pipe'] });
  let buffer = '';
  let id = 0;
  let stderr = '';
  const waiting = new Map();
  child.stderr.on('data', chunk => (stderr += chunk));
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

/**
 * A run: the binary, its environment and MCP session, and the ledger. Cases call `call`, `pages`, `walkCli`,
 * `check` and `unverified` while `current` names the case they belong to.
 */
export class Run {
  constructor({ bin, env, cwd, mcp, tools }) {
    Object.assign(this, { bin, env, cwd, mcp, tools });
    this.cases = [];
    this.current = undefined;
    this.sent = new Map();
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

  record(tool, input) {
    const sent = sentSelectors(input);
    const held = this.sent.get(tool) ?? {
      operation: new Set(),
      view: new Set(),
    };
    for (const key of ['operation', 'view'])
      for (const value of sent[key]) held[key].add(value);
    this.sent.set(tool, held);
  }

  /** The CLI's reply to one call, parsed, with its exit status. */
  cli(tool, input, { env = this.env } = {}) {
    const ran = spawnSync(this.bin, [tool, JSON.stringify(input), '--json'], {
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
    return { reply, status: ran.status };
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
  async call(tool, input, { cli = true, label } = {}) {
    this.record(tool, input);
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
    if (cli) {
      const t = performance.now();
      const ran = this.cli(tool, input);
      entry.cliMs = Math.round(performance.now() - t);
      const diff = differences(normalized(ran.reply), normalized(reply));
      entry.parity = diff.length ? diff : true;
      if (diff.length)
        this.check(`CLI = MCP for ${label ?? tool}`, false, diff);
    }
    this.current.calls.push(entry);
    return reply;
  }

  /** Follows every top-level next on MCP; the pages in order. Page 1 is also compared with the CLI. */
  async pages(tool, input, { label, max = 500 } = {}) {
    const out = [];
    let next = input;
    for (let page = 0; page < max && next; page += 1) {
      const reply = await this.call(tool, next, {
        cli: page === 0,
        label: `${label ?? tool} page ${page + 1}`,
      });
      out.push(reply);
      if (reply.next && reply.next.tool !== tool)
        throw new Error(
          `page ${page + 1} continues with ${reply.next.tool}, not ${tool}`
        );
      next = reply.next?.input;
    }
    if (next)
      this.check(
        `${label ?? tool}: walk ends within ${max} pages`,
        false,
        next
      );
    return out;
  }

  /** The continuation contract on the CLI (../walk.mjs): termination, no repeats, rows rebuilt once. */
  walkCli(tool, input, { label } = {}) {
    this.record(tool, input);
    const run = args =>
      spawnSync(this.bin, args, {
        cwd: this.cwd,
        env: this.env,
        encoding: 'utf8',
        maxBuffer: 2 ** 31,
      });
    const schema = () =>
      JSON.parse(run(['schema', tool, '--view', 'output', '--json']).stdout);
    const result = walk({ tool, input, run, schema });
    this.check(
      `${label ?? tool}: continuation contract (dev walk)`,
      result.violations.length === 0,
      result.violations.slice(0, 5)
    );
    return result;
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

/** Every process whose command line names `marker` (a path only this run uses), stopped by PID. */
export function stopProcessesNaming(marker) {
  const listed =
    spawnSync('ps', ['-axo', 'pid=,command='], { encoding: 'utf8' }).stdout ??
    '';
  const pids = listed
    .split('\n')
    .map(line => line.trim().match(/^(\d+)\s+(.*)$/))
    .filter(
      match =>
        match && match[2].includes(marker) && Number(match[1]) !== process.pid
    )
    .map(match => Number(match[1]));
  for (const pid of pids) {
    try {
      process.kill(pid, 'SIGTERM');
    } catch {
      /* already gone */
    }
  }
  return pids;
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
    failed: rowsOut.reduce((n, row) => n + row.failed, 0),
    unverified: rowsOut.reduce((n, row) => n + row.unverified, 0),
  };
}
