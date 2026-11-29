import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { diffGraphs } from '../src/runtime/diff.ts';
import { tempDir } from './test-tmp.mjs';

const commands = fileURLToPath(new URL('../src/runtime/commands/', import.meta.url));

function fixture() {
  const base = tempDir('graph-diff-surfaces-');
  const root = join(base, 'repo');
  mkdirSync(root);
  const ids = ['entry.ts', ...Array.from({ length: 24 }, (_, i) => `lib/節点-${i}.ts`)];
  const graph = (changed) => {
    const files = [...ids, ...(changed ? ['added.ts'] : [])];
    const D = {
      section: root,
      files: files.map(id => ({ id, label: id, language: 'typescript', chunk: id.startsWith('lib/') ? 'lib' : 'root' })),
      symbols: files.map((file, i) => ({ id: `${file}#f${i}`, file, name: `f${i}`, kind: 'function', line: 1, endLine: 2, params: changed && i === 0 ? '(input: string)' : '()' })),
      calls: changed ? ids.slice(1).map((file, i) => ({ source: 'entry.ts#f0', target: `${file}#f${i + 1}`, line: i + 2, lines: [i + 2, i + 30], count: 2, confidence: 'high', via: 'graph', resolution: ['import'] })) : [],
      imports: ids.slice(1, changed ? undefined : 2).map((target, i) => ({ source: 'entry.ts', target, line: i + 1, lines: [i + 1], count: 1, confidence: 'high', resolution: ['static-import'], load: 'eager' })),
    };
    computeMetrics(D);
    return D;
  };
  const beforeData = graph(false), afterData = graph(true);
  const before = join(base, 'before.json'), after = join(base, 'after.json');
  writeFileSync(before, JSON.stringify(beforeData));
  writeFileSync(after, JSON.stringify(afterData));
  return { base, before, after, beforeData, afterData, env: { ...process.env, OCTOCODE_HOME: join(base, 'home') } };
}

const cli = (f, args) => spawnSync(process.execPath, [join(commands, 'diff.ts'), ...args], { encoding: 'utf8', cwd: f.base, env: f.env });
const firstArgs = (f, tokens = 2000) => ({ before: f.before, after: f.after, tokens, format: 'json' });
const cliArgs = args => [args.before, args.after, '--json', '--tokens', String(args.tokens), ...(args.cursor ? ['--cursor', args.cursor] : [])];

async function mcp(t, f) {
  const child = spawn(process.execPath, [join(commands, 'mcp.ts')], { cwd: f.base, env: f.env, stdio: ['pipe', 'pipe', 'ignore'] });
  t.after(() => child.kill());
  const pending = new Map();
  let id = 0;
  createInterface({ input: child.stdout }).on('line', line => {
    const reply = JSON.parse(line);
    pending.get(reply.id)?.(reply);
  });
  const ask = (method, params) => new Promise(resolve => {
    const current = ++id;
    pending.set(current, resolve);
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: current, method, params })}\n`);
  });
  await ask('initialize', { protocolVersion: '2025-06-18', capabilities: {} });
  return args => ask('tools/call', { name: 'diff_graph', arguments: args });
}

// Array elements are indivisible evidence. Merge only the collection containers;
// repeated scalar routing facts must be identical rather than overwritten.
function collect(pages) {
  const result = {};
  const merge = (into, from, top = false) => {
    for (const [key, value] of Object.entries(from)) {
      if (top && ['pagination', 'next'].includes(key)) continue;
      if (Array.isArray(value)) into[key] = [...(into[key] ?? []), ...value];
      else if (value && typeof value === 'object') merge(into[key] ??= {}, value);
      else if (!(key in into)) into[key] = value;
      else assert.deepEqual(into[key], value, `stable scalar ${key}`);
    }
  };
  for (const page of pages) merge(result, page, true);
  return result;
}

function continuation(f, page) {
  assert.equal(page.pagination.tokens, Math.ceil(JSON.stringify(page).length / 4), 'the size estimate includes snapshot metadata and executable continuation');
  assert.ok(page.pagination.tokens <= page.pagination.budget || page.pagination.oversized === true, 'over-budget whole evidence is disclosed');
  if (!page.next) return undefined;
  assert.equal(page.next.tool, 'diff_graph');
  assert.equal(page.next.arguments.before, f.before);
  assert.equal(page.next.arguments.after, f.after);
  assert.equal(page.next.arguments.format, 'json');
  assert.equal(typeof page.next.arguments.cursor, 'string');
  return page.next.arguments;
}

test('CLI snapshot diffs page every evidence collection through executable continuations', () => {
  const f = fixture();
  const pages = [], seen = new Set();
  let args = firstArgs(f);
  while (args) {
    assert.ok(!seen.has(args.cursor), 'the continuation advances');
    seen.add(args.cursor);
    const proc = cli(f, cliArgs(args));
    assert.equal(proc.status, 0, proc.stderr);
    const page = JSON.parse(proc.stdout);
    assert.ok(page.pagination, 'the public diff result states its delivery boundary');
    pages.push(page);
    args = continuation(f, page);
  }
  assert.ok(pages.length > 1);
  assert.deepEqual(collect(pages), diffGraphs(f.beforeData, f.afterData), 'every import, call, declaration, edge, finding and scope fact is preserved exactly once');
});

test('MCP diff pages share CLI snapshot identity and reconstruct the complete diff', { timeout: 30000 }, async t => {
  const f = fixture();
  const call = await mcp(t, f);
  const pages = [], seen = new Set();
  let args = firstArgs(f);
  while (args) {
    assert.ok(!seen.has(args.cursor));
    seen.add(args.cursor);
    const reply = await call(args);
    assert.notEqual(reply.result?.isError, true, reply.result?.content?.[0]?.text);
    assert.equal(reply.error, undefined);
    const page = JSON.parse(reply.result.content[0].text);
    const proc = cli(f, cliArgs(args));
    assert.equal(proc.status, 0, proc.stderr);
    assert.deepEqual(page, JSON.parse(proc.stdout), 'the same continuation runs through either public interface');
    pages.push(page);
    args = continuation(f, page);
  }
  assert.ok(pages.length > 1);
  assert.deepEqual(collect(pages), diffGraphs(f.beforeData, f.afterData));
});

test('diff continuations reject changed snapshot bytes instead of mixing revisions', { timeout: 30000 }, async t => {
  const f = fixture();
  const call = await mcp(t, f);
  const first = cli(f, cliArgs(firstArgs(f)));
  assert.equal(first.status, 0, first.stderr);
  const args = continuation(f, JSON.parse(first.stdout));
  assert.ok(args);
  f.afterData.symbols[0].params = '(changed: boolean)';
  writeFileSync(f.after, JSON.stringify(f.afterData));
  const stale = cli(f, cliArgs(args));
  assert.notEqual(stale.status, 0);
  assert.match(stale.stderr + stale.stdout, /stale|changed|snapshot|restart/i);
  const reply = await call(args);
  assert.ok(reply.result?.isError || reply.error);
  assert.match(JSON.stringify(reply), /stale|changed|snapshot|restart/i);
});

test('CLI and MCP refuse invalid diff token budgets rather than coercing them', { timeout: 30000 }, async t => {
  const f = fixture();
  const call = await mcp(t, f);
  for (const tokens of [0, -1, 1.5, '600', null]) {
    const reply = await call({ ...firstArgs(f), tokens });
    assert.ok(reply.result?.isError || reply.error, `MCP accepted ${JSON.stringify(tokens)}`);
    assert.match(JSON.stringify(reply), /tokens|integer|number|positive/i);
  }
  for (const tokens of ['0', '-1', '1.5', 'NaN', String(Number.MAX_SAFE_INTEGER + 1)]) {
    const proc = cli(f, [f.before, f.after, '--json', '--tokens', tokens]);
    assert.notEqual(proc.status, 0, tokens);
    assert.match(proc.stderr + proc.stdout, /tokens|integer|number|positive/i);
  }
});

test('text diff replies disclose partial output and carry the executable continuation', { timeout: 30000 }, async t => {
  const f = fixture();
  const args = firstArgs(f);
  const machine = cli(f, cliArgs(args));
  assert.equal(machine.status, 0, machine.stderr);
  const page = JSON.parse(machine.stdout);
  assert.ok(page.next, 'fixture needs another evidence page');
  const text = cli(f, cliArgs(args).filter(arg => arg !== '--json'));
  assert.equal(text.status, 0, text.stderr);
  const call = await mcp(t, f);
  const reply = await call({ ...args, format: 'text' });
  assert.notEqual(reply.result?.isError, true, reply.result?.content?.[0]?.text);
  for (const output of [text.stdout, reply.result.content[0].text]) {
    assert.match(output, /page|showing|remaining|continue/i, 'text discloses that the result is only a page');
    assert.ok(output.includes(page.next.arguments.cursor), 'the exact issued cursor is reachable from the text reply');
    assert.ok(output.includes(f.before) && output.includes(f.after), 'the continuation pins both saved snapshot files');
  }
});
