import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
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

test('quick separates membership from declarations, pins ordered files and agrees across transports', async t => {
  const f = fixture();
  const ask = await mcp(t, f);
  const args = {before:f.before,after:f.after,format:'json',view:'quick'};
  const p=cli(f,[f.before,f.after,'--quick','--json']);
  assert.equal(p.status,0,p.stderr);
  const d=JSON.parse(p.stdout);
  assert.deepEqual(JSON.parse((await ask(args)).result.content[0].text),d);
  assert.ok(p.stdout.length<=2048);
  assert.equal(d.structure.status,'changed');
  assert.equal(d.structure.counts.calls,24);
  assert.equal(d.structure.counts.callGraphMembership,1);
  assert.equal(d.structure.counts.symbolEvidence,1);
  assert.equal(d.structure.counts.declarations,null);
  assert.equal(d.source.status,'unavailable');
  const action=d.details.arguments;
  const full=JSON.parse((await ask(action)).result.content[0].text);
  assert.equal(full.summary.declarationsAdded,0);
  assert.equal(full.summary.callGraphSymbolsAdded,1);
  assert.doesNotMatch(JSON.stringify(full.review),/declaration added/);
  assert.equal((await ask({...action,before:f.after,after:f.before})).result.isError,true);
  writeFileSync(f.after,JSON.stringify(f.beforeData));
  assert.equal((await ask(action)).result.isError,true);
  const equal=JSON.parse((await ask(args)).result.content[0].text);
  assert.equal(equal.structure.status,'unchanged');
  assert.equal(equal.source.status,'unavailable');
});

test('quick excludes outside changes and rejects disjoint scopes even with identical files',()=>{
  const f=fixture();
  const side=(file,scopes,data)=>writeFileSync(file,JSON.stringify({...data,coverage:{scopes,isPartial:true}}));
  side(f.before,['lib'],f.beforeData);
  side(f.after,['lib','extra'],f.afterData);
  const run=()=>cli(f,[f.before,f.after,'--quick','--json']);
  const d=JSON.parse(run().stdout);
  assert.deepEqual(d.scope.shared,['lib']);
  assert.equal(d.structure.status,'partial');
  assert.equal(d.structure.counts.files,0);
  side(f.after,['other'],f.beforeData);
  assert.match(run().stderr,/shared scope/);
});

test('profile view preserves workload and pins on every CLI and MCP page',async t=>{
 const f=fixture(),ask=await mcp(t,f);
 const stacks=[{parent:-1,frame:{name:'(root)',reason:'(root)'},self:0,samples:0},...f.beforeData.symbols.map(s=>({parent:0,frame:{file:s.file,name:s.name,symbol:s.id},self:1,samples:1}))];
 const provider={format:'cpuprofile',sha256:'a'.repeat(64),unit:'us',sampled:25,mapped:25,workload:'tiny',timing:'timeDeltas',comparisonKey:'a',stacks};
 for(const path of [f.before,f.after])writeFileSync(path,JSON.stringify({...f.beforeData,enrichment:{providers:[provider],relations:[]}}));
 const args={...firstArgs(f,900),profiles:'cpu',workload:'tiny'};
 const first=cli(f,[...cliArgs(args),'--profiles','cpu','--workload','tiny']);
 assert.equal(first.status,0,first.stderr);
 let page=JSON.parse((await ask(args)).result.content[0].text);
 assert.deepEqual(page,JSON.parse(first.stdout));
 assert.equal(page.next.arguments.workload,'tiny');
 assert.equal((await ask({...page.next.arguments,workload:'wrong'})).result.isError,true);
 const paths=[];
 while(true){
  paths.push(...page.paths);
  if(!page.next)break;
  page=JSON.parse((await ask(page.next.arguments)).result.content[0].text);
 }
 assert.equal(paths.length,25);
 assert.equal(new Set(paths.map(p=>p.before.frames.at(-1).symbol)).size,25);
});

test('equal quick reviews survive corrupt derived records without trusting stale bytes',()=>{
 const f=fixture();
 const run=()=>JSON.parse(cli(f,[f.before,f.before,'--quick','--json']).stdout);
 const first=run();
 const dir=join(f.env.OCTOCODE_HOME,'graph-cache','derived','equal-review-v1');
 const file=readdirSync(dir,{recursive:true}).find(s=>s.endsWith('.gz'));
 assert.ok(file);
 writeFileSync(join(dir,file),'corrupt');
 assert.deepEqual(run(),first);
 writeFileSync(f.before,JSON.stringify({files:[],section:f.base}));
 const changed=run();
 assert.notEqual(changed.details.arguments.pair,first.details.arguments.pair);
 assert.equal(changed.structure.status,'partial');
 assert.equal(changed.structure.counts.calls,null);
});
