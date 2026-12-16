import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { tempDir } from './test-tmp.mjs';

async function client(t, base, mode = 'mcp') {
  const command = fileURLToPath(new URL(`../src/runtime/commands/${mode}.ts`, import.meta.url));
  const child = spawn(process.execPath, [command], { env: { ...process.env, OCTOCODE_HOME: join(base, 'home') }, stdio: ['pipe', 'pipe', 'pipe'] });
  t.after(() => child.kill());
  let id = 0;
  const pending = new Map();
  createInterface({ input: child.stdout }).on('line', line => {
    const message = JSON.parse(line);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  });
  const request = (method, params) => new Promise(resolve => {
    const key = ++id;
    pending.set(key, resolve);
    child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: key, method, params })}\n`);
  });
  await request('initialize', { protocolVersion: '2025-06-18', capabilities: {} });
  return { request, call: (name, args) => request('tools/call', { name, arguments: args }) };
}

function fixture() {
  const base = tempDir('graph-tool-pages-');
  const out = join(base, 'result');
  mkdirSync(out);
  const files = Array.from({ length: 80 }, (_, i) => ({ id: `file-${i}.ts`, label: `file-${i}.ts`, chunk: 'root' }));
  const imports = files.slice(1).map((file, i) => ({ source: files[0].id, target: file.id, line: i + 1, lines: [i + 1], confidence: 'high', resolution: ['static-import'] }));
  writeFileSync(join(out, 'data.json'), JSON.stringify({ section: base, files, imports, symbols: [], calls: [] }));
  const rules = join(base, 'rules.json');
  writeFileSync(rules, JSON.stringify({ forbidden: [{ name: 'boundary', severity: 'error', from: { path: '^file-0\\.ts$' }, to: { path: '^file-' } }] }));
  const links = files.slice(1).map((file, i) => ({ id: `link-${i}`, source: files[0].id, target: file.id, relation: 'relates', claim: `Evidence ${i}`, proposedBy: 'test', confidence: 'candidate', check: 'ok', anchors: [{ path: file.id, line: i + 1, quote: 'whole quoted evidence '.repeat(10), hash: String(i) }] }));
  writeFileSync(join(out, 'links.json'), JSON.stringify({ version: 1, links }));
  return { base, out, rules, links };
}

test('remaining saved MCP answers advertise and execute whole-evidence continuations', { timeout: 30000 }, async t => {
  const f = fixture();
  const c = await client(t, f.base);
  const tools = (await c.request('tools/list', {})).result.tools;
  for (const name of ['check_graph', 'link_graph']) {
    const schema = tools.find(tool => tool.name === name).inputSchema.properties;
    assert.equal(schema.tokens?.type, 'integer');
    assert.equal(schema.cursor?.type, 'string');
  }
  for (const [name, args, field, expected] of [
    ['link_graph', { result: f.out, action: 'list', tokens: 600 }, 'links', f.links],
    ['check_graph', { result: f.out, rules: f.rules, format: 'json', tokens: 600 }, 'violations', null],
  ]) {
    let next = { tool: name, arguments: args };
    const all = [], seen = new Set();
    let pages = 0;
    while (next) {
      assert.ok(!seen.has(next.arguments.cursor));
      seen.add(next.arguments.cursor);
      const reply = await c.call(next.tool, next.arguments);
      assert.equal(reply.error, undefined);
      const body = JSON.parse(reply.result.content[0].text);
      assert.deepEqual(reply.result.structuredContent, body);
      assert.ok(body.pagination, JSON.stringify(body));
      assert.ok(body.pagination.tokens <= body.pagination.budget || body.pagination.oversized);
      assert.equal(Boolean(reply.result.isError), name === 'check_graph', 'failure state belongs to the whole check');
      all.push(...body[field]);
      next = body.next;
      pages++;
    }
    assert.ok(pages > 1);
    if (expected) assert.deepEqual(all, expected);
    else {
      assert.equal(all.length, f.links.length);
      assert.equal(new Set(all.map(row => row.to)).size, all.length);
    }
  }
});

test('continuation controls are rejected for link mutations before writing', { timeout: 30000 }, async t => {
  const f = fixture();
  const c = await client(t, f.base);
  const reply = await c.call('link_graph', { result: f.out, action: 'remove', id: f.links[0].id, tokens: 600 });
  assert.equal(reply.result.isError, true);
  assert.match(reply.result.content[0].text, /list|pagination|tokens/);
});

test('link list continuations run across CLI processes and retain the original evidence', () => {
  const f = fixture();
  const command = fileURLToPath(new URL('../src/runtime/commands/link.ts', import.meta.url));
  const evidence = [];
  let cursor;
  do {
    const result = spawnSync(process.execPath, [command, f.out, 'list', '--tokens', '600', ...(cursor ? ['--cursor', cursor] : [])], { encoding: 'utf8', env: { ...process.env, OCTOCODE_HOME: join(f.base, 'home') } });
    assert.equal(result.status, 0, result.stderr);
    const page = JSON.parse(result.stdout);
    assert.ok(page.pagination);
    evidence.push(...page.links);
    cursor = page.next?.arguments.cursor;
    // Subsequent pages replay the same recorded answer even if the current link list changes.
    writeFileSync(join(f.out, 'links.json'), JSON.stringify({ version: 1, links: [] }));
  } while (cursor);
  assert.deepEqual(evidence, f.links);
});

test('channel wiki pages replay saved markdown without a viewer or repeated reads', { timeout: 30000 }, async t => {
  const f = fixture();
  const c = await client(t, f.base, 'channel');
  const pages = join(f.out, 'wiki', 'pages');
  mkdirSync(pages, { recursive: true });
  const markdown = `# Evidence\r\n${Array.from({ length: 90 }, (_, i) => `Line ${i}: source evidence stays whole.\n`).join('')}`;
  writeFileSync(join(pages, 'evidence.md'), markdown);
  let next = { tool: 'wiki_read', arguments: { result: f.out, slug: 'evidence', tokens: 400 } };
  const parts = [];
  while (next) {
    const reply = await c.call(next.tool, next.arguments);
    assert.notEqual(reply.result.isError, true, reply.result.content[0].text);
    const page = JSON.parse(reply.result.content[0].text);
    parts.push(page.markdown);
    next = page.next;
    writeFileSync(join(pages, 'evidence.md'), 'Changed after first page');
  }
  assert.ok(parts.length > 1);
  assert.equal(parts.join(''), markdown);
  const lint = await c.call('wiki_lint', { result: f.out, tokens: 400 });
  assert.equal(lint.result.isError, true);
  const result = JSON.parse(lint.result.content[0].text);
  assert.equal(result.failed, true);
  assert.ok(result.issueCount > 0);
});

test('relative saved-result continuations transfer from MCP to CLI unchanged', { timeout: 30000 }, async t => {
  const f = fixture();
  const c = await client(t, f.base);
  const first = await c.call('link_graph', { result: relative(process.cwd(), f.out), action: 'list', tokens: 600 });
  const next = JSON.parse(first.result.content[0].text).next.arguments;
  const command = fileURLToPath(new URL('../src/runtime/commands/link.ts', import.meta.url));
  const result = spawnSync(process.execPath, [command, next.result, next.action, '--tokens', String(next.tokens), '--cursor', next.cursor], { encoding: 'utf8', env: { ...process.env, OCTOCODE_HOME: join(f.base, 'home') } });
  assert.equal(result.status, 0, result.stderr);
  assert.ok(JSON.parse(result.stdout).links.length > 0);
});
