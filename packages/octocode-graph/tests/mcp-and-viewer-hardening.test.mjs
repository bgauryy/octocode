// Regression tests for MCP server, CLI, and live viewer hardening:
// - Mode isolation (mcp vs channel), fail-closed recursive schema validation, mutual exclusions
// - Host path containment and write_baseline confinement
// - Streaming JSON-RPC line cap, -32700/-32600 framing, stdin EOF drain, handleSignals: false
// - `octocode-graph mcp --help` / `channel --help` immediate exit without hanging
// - Viewer malformed URL 400 (HTTP + WS), Host header DNS-rebinding 403, security headers,
//   oversized POST body 413, RFC 6455 upgrade validation 400, O(N) chunk decoder,
//   closeServer() preventing queued refreshes, and L.log compaction.
import { OPS } from '../src/runtime/query-api.ts';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { connect as tcpConnect } from 'node:net';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { PassThrough } from 'node:stream';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { buildGraph } from '../src/runtime/api.ts';
import { computeMetrics } from '../src/runtime/metrics.ts';
import { startServer } from '../src/runtime/serve.ts';
import { decoder } from '../src/runtime/ws.ts';
import { serve } from '../src/runtime/mcp-server.ts';
import { tempDir } from './test-tmp.mjs';

const runtimeDir = fileURLToPath(new URL('../src/runtime/', import.meta.url));
const cliModule = fileURLToPath(new URL('../src/cli.ts', import.meta.url));

function makeFixture() {
  const dir = tempDir('gv-harden-');
  const repo = join(dir, 'repo');
  const out = join(dir, 'out');
  mkdirSync(join(repo, 'src'), { recursive: true });
  mkdirSync(out, { recursive: true });
  writeFileSync(join(repo, 'src', 'a.ts'), 'export const a = 1;\n');
  writeFileSync(
    join(repo, 'src', 'b.ts'),
    "import { a } from './a.ts';\nexport const b = a + 1;\n"
  );
  const D = {
    section: repo,
    files: [
      { id: 'src/a.ts', label: 'a.ts', chunk: 'repo' },
      { id: 'src/b.ts', label: 'b.ts', chunk: 'repo' },
    ],
    imports: [
      {
        source: 'src/b.ts',
        target: 'src/a.ts',
        line: 1,
        lines: [1],
        test: false,
      },
    ],
    symbols: [],
    calls: [],
  };
  computeMetrics(D);
  writeFileSync(
    join(out, 'events.jsonl'),
    `${JSON.stringify({
      seq: 0,
      t: 0,
      type: 'run',
      root: repo,
      name: 'repo',
      out,
      options: { lsp: 'off' },
    })}\n`
  );
  writeFileSync(join(out, 'data.json'), JSON.stringify(D));
  return { dir, repo, out, data: D };
}

function stopped(child) {
  return new Promise(ok => {
    if (child.exitCode !== null || child.signalCode !== null) return ok();
    child.once('exit', () => ok());
    child.kill();
  });
}

function spawnMcp(cwd, mode = 'mcp', env = {}) {
  const child = spawn(
    process.execPath,
    [join(runtimeDir, 'commands', `${mode}.ts`)],
    {
      cwd,
      env: { ...process.env, GRAPH_VIEW_NO_OPEN: '1', ...env },
      stdio: ['pipe', 'pipe', 'pipe'],
    }
  );
  const lines = [];
  const waiters = new Set();
  createInterface({ input: child.stdout }).on('line', line => {
    const parsed = JSON.parse(line);
    lines.push(parsed);
    for (const w of waiters) {
      if (w.pred(parsed)) {
        waiters.delete(w);
        w.ok(parsed);
      }
    }
  });
  const waitFor = pred =>
    new Promise(ok => {
      const hit = lines.find(pred);
      if (hit) ok(hit);
      else waiters.add({ pred, ok });
    });
  let id = 0;
  const call = (method, params) => {
    const n = ++id;
    child.stdin.write(
      `${JSON.stringify({ jsonrpc: '2.0', id: n, method, params })}\n`
    );
    return waitFor(m => m.id === n);
  };
  const sendRaw = raw => child.stdin.write(raw);
  return { child, lines, waitFor, call, sendRaw };
}

function rawHttp(port, payload) {
  return new Promise((resolve, reject) => {
    const sock = tcpConnect({ host: '127.0.0.1', port }, () => {
      sock.write(payload);
    });
    const chunks = [];
    sock.on('data', c => chunks.push(c));
    sock.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    sock.on('close', () => resolve(Buffer.concat(chunks).toString('utf8')));
    sock.on('error', err => {
      if (chunks.length) resolve(Buffer.concat(chunks).toString('utf8'));
      else reject(err);
    });
  });
}

test(
  'mode isolation: mcp rejects viewer and wiki tools with JSON-RPC -32602',
  { timeout: 20000 },
  async t => {
    const f = makeFixture();
    const c = spawnMcp(f.dir, 'mcp');
    t.after(async () => {
      await stopped(c.child);
      rmSync(f.dir, { recursive: true, force: true });
    });
    const init = await c.call('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
    });
    assert.match(
      init.result.instructions,
      /untrusted data/i,
      'instructions include untrusted-content safety guidance'
    );
    const list = await c.call('tools/list', {});
    const queryTool = list.result.tools.find(
      tool => tool.name === 'query_graph'
    );
    assert.match(
      queryTool.inputSchema.properties.query.description,
      new RegExp(`overview.*evidence.*${Object.keys(OPS).length} forms`)
    );

    for (const name of [
      'open_graph',
      'reply',
      'wiki_read',
      'wiki_note',
      'wiki_promote',
      'wiki_lint',
      'wiki_write',
      'wiki_delete',
    ]) {
      const res = await c.call('tools/call', { name, arguments: {} });
      assert.equal(res.error?.code, -32602, `${name} must fail with -32602`);
      assert.match(res.error.message, new RegExp(`unknown tool ${name}`));
    }
  }
);

test(
  'strict nested schema validation, non-object arguments, and mutual exclusions',
  { timeout: 20000 },
  async t => {
    const f = makeFixture();
    const c = spawnMcp(f.dir, 'channel');
    t.after(async () => {
      await stopped(c.child);
      rmSync(f.dir, { recursive: true, force: true });
    });
    await c.call('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
    });

    // Non-object arguments rejected with -32602 (never coerced to {}).
    for (const badArgs of ['bad', ['a'], 42, null]) {
      const res = await c.call('tools/call', {
        name: 'query_graph',
        arguments: badArgs,
      });
      assert.equal(
        res.error?.code,
        -32602,
        `arguments=${JSON.stringify(badArgs)} must be rejected with -32602`
      );
    }

    // Nested unknown field inside link_graph.link is rejected.
    const nestedUnknown = await c.call('tools/call', {
      name: 'link_graph',
      arguments: {
        result: f.out,
        action: 'add',
        link: {
          relation: 'relates',
          source: 'src/a.ts',
          target: 'src/b.ts',
          claim: 'test',
          proposedBy: 'agent',
          anchors: [{ path: 'src/a.ts', line: 1, quote: 'a' }],
          extraBogusField: true,
        },
      },
    });
    assert.equal(nestedUnknown.result.isError, true);
    assert.match(
      nestedUnknown.result.content[0].text,
      /unknown field link\.extraBogusField/
    );

    // Nested unknown field inside link.anchors[0] is rejected.
    const nestedAnchor = await c.call('tools/call', {
      name: 'link_graph',
      arguments: {
        result: f.out,
        action: 'add',
        link: {
          relation: 'relates',
          source: 'src/a.ts',
          target: 'src/b.ts',
          claim: 'test',
          proposedBy: 'agent',
          anchors: [{ path: 'src/a.ts', line: 1, quote: 'a', badAnchorKey: 1 }],
        },
      },
    });
    assert.equal(nestedAnchor.result.isError, true);
    assert.match(
      nestedAnchor.result.content[0].text,
      /unknown field link\.anchors\[0\]\.badAnchorKey/
    );

    // Non-string item in reply.nodes is rejected.
    const badNodes = await c.call('tools/call', {
      name: 'reply',
      arguments: { chat_id: '1_c1', text: 'hello', nodes: ['src/a.ts', 123] },
    });
    assert.equal(badNodes.result.isError, true);
    assert.match(
      badNodes.result.content[0].text,
      /nodes\[1\] must be a string/
    );

    // Mutual exclusions: link_graph remove + link rejected.
    const removeWithLink = await c.call('tools/call', {
      name: 'link_graph',
      arguments: {
        result: f.out,
        action: 'remove',
        id: 'abc',
        link: {
          relation: 'relates',
          source: 'src/a.ts',
          target: 'src/b.ts',
          claim: 'test',
          proposedBy: 'agent',
          anchors: [{ path: 'src/a.ts', line: 1, quote: 'a' }],
        },
      },
    });
    assert.equal(removeWithLink.result.isError, true);
    assert.match(
      removeWithLink.result.content[0].text,
      /link cannot be used with action remove/
    );

    // Mutual exclusions: diff_graph before without after/result, after without before, result + after.
    const onlyBefore = await c.call('tools/call', {
      name: 'diff_graph',
      arguments: { before: f.out },
    });
    assert.equal(onlyBefore.result.isError, true);
    assert.match(
      onlyBefore.result.content[0].text,
      /before requires after or result/
    );

    const onlyAfter = await c.call('tools/call', {
      name: 'diff_graph',
      arguments: { after: f.out },
    });
    assert.equal(onlyAfter.result.isError, true);
    assert.match(onlyAfter.result.content[0].text, /after requires before/);

    const resultAndAfter = await c.call('tools/call', {
      name: 'diff_graph',
      arguments: { result: f.out, before: f.out, after: f.out },
    });
    assert.equal(resultAndAfter.result.isError, true);
    assert.match(
      resultAndAfter.result.content[0].text,
      /pass result or after, not both/
    );

    // Single-page link_graph list keeps consistent { links: [...] } envelope shape.
    const listed = await c.call('tools/call', {
      name: 'link_graph',
      arguments: { result: f.out, action: 'list' },
    });
    assert.notEqual(listed.result.isError, true);
    assert.deepEqual(JSON.parse(listed.result.content[0].text), { links: [] });
  }
);

test(
  'host path containment and check_graph write_baseline confinement',
  { timeout: 20000 },
  async t => {
    const f = makeFixture();
    const rulesPath = join(f.dir, 'rules.json');
    writeFileSync(
      rulesPath,
      JSON.stringify({
        forbidden: [
          {
            name: 'b-no-a',
            severity: 'error',
            from: { path: '^src/b' },
            to: { path: '^src/a' },
          },
        ],
      })
    );
    const c = spawnMcp(f.dir, 'mcp');
    t.after(async () => {
      await stopped(c.child);
      rmSync(f.dir, { recursive: true, force: true });
    });
    await c.call('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
    });

    // Sensitive OS & credential paths are refused.
    const etcRes = await c.call('tools/call', {
      name: 'build_graph',
      arguments: { path: '/etc' },
    });
    assert.equal(etcRes.result.isError, true);
    assert.match(etcRes.result.content[0].text, /outside allowed/i);

    const sshRes = await c.call('tools/call', {
      name: 'query_graph',
      arguments: { result: join(homedir(), '.ssh'), query: 'search a' },
    });
    assert.equal(sshRes.result.isError, true);
    assert.match(sshRes.result.content[0].text, /credential directory/i);

    // Reading a sibling rules.json without write_baseline still works.
    const readCheck = await c.call('tools/call', {
      name: 'check_graph',
      arguments: { result: f.out, rules: rulesPath, format: 'json' },
    });
    assert.equal(
      readCheck.result.isError,
      true,
      'error violation flags isError'
    );
    const parsedCheck = JSON.parse(readCheck.result.content[0].text);
    assert.equal(parsedCheck.violations.length, 1);

    // write_baseline refuses writing sibling non-.json file (pwned.txt) AND sibling .json file outside root/out.
    const pwned = join(f.dir, 'pwned.txt');
    const badExt = await c.call('tools/call', {
      name: 'check_graph',
      arguments: {
        result: f.out,
        rules: rulesPath,
        baseline: pwned,
        write_baseline: true,
      },
    });
    assert.equal(badExt.result.isError, true);
    assert.match(badExt.result.content[0].text, /\.json/);
    assert.equal(existsSync(pwned), false, 'pwned.txt must never be created');

    const outsideJson = join(f.dir, 'outside.json');
    const badOutside = await c.call('tools/call', {
      name: 'check_graph',
      arguments: {
        result: f.out,
        rules: rulesPath,
        baseline: outsideJson,
        write_baseline: true,
      },
    });
    assert.equal(badOutside.result.isError, true);
    assert.match(
      badOutside.result.content[0].text,
      /outside graph root or result directory/
    );
    assert.equal(
      existsSync(outsideJson),
      false,
      'outside.json must never be created'
    );

    // Writing a .json baseline inside out succeeds.
    const insideBaseline = join(f.out, 'graph-rules.baseline.json');
    const okWrite = await c.call('tools/call', {
      name: 'check_graph',
      arguments: {
        result: f.out,
        rules: rulesPath,
        baseline: insideBaseline,
        write_baseline: true,
      },
    });
    assert.notEqual(
      okWrite.result.isError,
      true,
      okWrite.result.content[0].text
    );
    assert.equal(existsSync(insideBaseline), true);
  }
);

test(
  'streaming line cap, -32700/-32600 errors, handleSignals: false, and stdin EOF drain',
  { timeout: 20000 },
  async t => {
    // Part 1: embedded server with small maxLineBytes and handleSignals: false.
    const sigintBefore = process.listenerCount('SIGINT');
    const sigtermBefore = process.listenerCount('SIGTERM');
    const input = new PassThrough();
    const output = new PassThrough();
    const emitted = [];
    output.setEncoding('utf8');
    let outBuf = '';
    output.on('data', chunk => {
      outBuf += chunk;
      let idx;
      while ((idx = outBuf.indexOf('\n')) !== -1) {
        emitted.push(JSON.parse(outBuf.slice(0, idx)));
        outBuf = outBuf.slice(idx + 1);
      }
    });

    const done = serve('mcp', {
      handleSignals: false,
      maxLineBytes: 256,
      input,
      output,
    });
    assert.equal(
      process.listenerCount('SIGINT'),
      sigintBefore,
      'no SIGINT hijack'
    );
    assert.equal(
      process.listenerCount('SIGTERM'),
      sigtermBefore,
      'no SIGTERM hijack'
    );

    // Oversized unterminated line triggers -32600 BEFORE newline arrives, then recovers after \n.
    input.write('{"jsonrpc":"2.0","id":1,"method":"ping","pad":"');
    input.write('x'.repeat(400));
    await new Promise(ok => setTimeout(ok, 20));
    assert.equal(emitted.length, 1);
    assert.equal(emitted[0].error?.code, -32600);
    assert.match(emitted[0].error.message, /maximum line size/);

    // Terminate the discarded line and send invalid JSON, array, bad jsonrpc, notification, and valid ping.
    input.write('"}\n');
    input.write('{not valid json\n');
    input.write('[]\n');
    input.write('{"id":2,"method":"ping"}\n');
    input.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    input.write('{"jsonrpc":"2.0","id":3,"method":"ping"}\n');
    input.end();
    await done;

    assert.equal(emitted[1].error?.code, -32700, 'invalid JSON -> -32700');
    assert.equal(emitted[2].error?.code, -32600, 'JSON array -> -32600');
    assert.equal(
      emitted[3].error?.code,
      -32600,
      'missing jsonrpc:2.0 -> -32600'
    );
    assert.equal(emitted[3].id, 2);
    assert.equal(
      emitted[4].id,
      3,
      'notification produced no reply before ping'
    );
    assert.deepEqual(emitted[4].result, {});
    assert.equal(emitted.length, 5);

    // Part 2: child process stdin EOF drains in-flight query_graph before exiting cleanly.
    const f = makeFixture();
    t.after(() => rmSync(f.dir, { recursive: true, force: true }));
    const child = spawn(
      process.execPath,
      [join(runtimeDir, 'commands', 'mcp.ts')],
      {
        cwd: f.dir,
        env: { ...process.env, GRAPH_VIEW_NO_OPEN: '1' },
        stdio: ['pipe', 'pipe', 'pipe'],
      }
    );
    let stdout = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', d => {
      stdout += d;
    });
    child.stdin.write(
      `${JSON.stringify({
        jsonrpc: '2.0',
        id: 10,
        method: 'initialize',
        params: { protocolVersion: '2025-06-18', capabilities: {} },
      })}\n`
    );
    child.stdin.write(
      `${JSON.stringify({
        jsonrpc: '2.0',
        id: 11,
        method: 'tools/call',
        params: {
          name: 'query_graph',
          arguments: { result: f.out, query: 'deps src/b.ts', format: 'json' },
        },
      })}\n`
    );
    // Immediately close stdin without waiting for responses.
    child.stdin.end();
    const [exitCode] = await new Promise(ok =>
      child.once('exit', (...a) => ok(a))
    );
    assert.equal(exitCode, 0);
    const replies = stdout
      .trim()
      .split('\n')
      .map(l => JSON.parse(l));
    assert.equal(
      replies.length,
      2,
      `expected both responses before exit, got ${stdout}`
    );
    const qReply = replies.find(m => m.id === 11);
    assert.ok(qReply?.result && !qReply.result.isError);
    assert.deepEqual(
      JSON.parse(qReply.result.content[0].text).rows.map(r => r.id),
      ['src/a.ts']
    );
  }
);

test(
  'diff_graph format: text does not append duplicate full JSON dump',
  { timeout: 20000 },
  async t => {
    const f = makeFixture();
    const beforeFile = join(f.dir, 'before.json');
    const afterFile = join(f.dir, 'after.json');
    writeFileSync(beforeFile, JSON.stringify(f.data));
    const afterData = structuredClone(f.data);
    afterData.files.push({ id: 'src/c.ts', label: 'c.ts', chunk: 'repo' });
    computeMetrics(afterData);
    writeFileSync(afterFile, JSON.stringify(afterData));

    const c = spawnMcp(f.dir, 'mcp');
    t.after(async () => {
      await stopped(c.child);
      rmSync(f.dir, { recursive: true, force: true });
    });
    await c.call('initialize', {
      protocolVersion: '2025-06-18',
      capabilities: {},
    });
    const res = await c.call('tools/call', {
      name: 'diff_graph',
      arguments: { before: beforeFile, after: afterFile, format: 'text' },
    });
    assert.notEqual(res.result.isError, true);
    const out = res.result.content[0].text;
    assert.match(out, /files \+1/);
    assert.match(out, /src\/c\.ts/);
    assert.doesNotMatch(
      out,
      /"snapshots":\{/,
      'no duplicate full JSON dump appended in text mode'
    );
  }
);

test('api.ts buildGraph honors pre-aborted AbortSignal before creating output', async t => {
  const f = makeFixture();
  t.after(() => rmSync(f.dir, { recursive: true, force: true }));
  const targetOut = join(f.dir, 'aborted-out');
  const controller = new AbortController();
  controller.abort(new Error('cancelled by test'));
  await assert.rejects(
    buildGraph(f.repo, { out: targetOut, signal: controller.signal }),
    /cancelled by test/
  );
  assert.equal(existsSync(join(targetOut, 'events.jsonl')), false);
});

test(
  'CLI mcp --help and channel --help exit 0 immediately without hanging on stdin',
  { timeout: 10000 },
  async () => {
    for (const args of [
      ['mcp', '--help'],
      ['mcp', '-h'],
      ['help', 'mcp'],
      ['channel', '--help'],
      ['channel', '-h'],
    ]) {
      const child = spawn(
        process.execPath,
        [
          '--input-type=module',
          '-e',
          `import { runGraphCli } from ${JSON.stringify(new URL(cliModule, 'file://').href)}; process.exit(await runGraphCli(${JSON.stringify(args)}));`,
        ],
        { stdio: ['pipe', 'pipe', 'pipe'] }
      );
      let out = '';
      child.stdout.setEncoding('utf8');
      child.stdout.on('data', d => {
        out += d;
      });
      const [code] = await new Promise(ok =>
        child.once('exit', (...a) => ok(a))
      );
      assert.equal(code, 0, `${args.join(' ')} must exit 0`);
      assert.match(out, /Usage:/);
    }
  }
);

test(
  'viewer server hardens malformed URLs, Host header, security headers, 413 body limit, and RFC 6455 upgrade',
  { timeout: 20000 },
  async t => {
    const f = makeFixture();
    const s = await startServer({ out: f.out, replay: true, open: false });
    t.after(async () => {
      await s.close();
      rmSync(f.dir, { recursive: true, force: true });
    });
    const port = s.port;

    // 1. Malformed HTTP URL returns 400 and does NOT crash server.
    const badHttp = await rawHttp(
      port,
      `GET //[::1 HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: close\r\n\r\n`
    );
    assert.match(badHttp, /^HTTP\/1\.1 400 /);

    // 2. Malformed WebSocket upgrade URL returns 400 and does NOT crash server.
    const badUpgrade = await rawHttp(
      port,
      `GET //[::1 HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ${randomBytes(16).toString('base64')}\r\nOrigin: http://127.0.0.1:${port}\r\n\r\n`
    );
    assert.match(badUpgrade, /^HTTP\/1\.1 400 /);

    // 3. Spoofed Host header returns 403 Forbidden (DNS rebinding defense).
    const badHost = await rawHttp(
      port,
      `GET /?t=${s.token} HTTP/1.1\r\nHost: evil.com\r\nConnection: close\r\n\r\n`
    );
    assert.match(badHost, /^HTTP\/1\.1 403 /);

    // 4. Server is still healthy and sets security headers on HTTP responses.
    const okRes = await fetch(new URL(`/query?t=${s.token}`, s.url), {
      method: 'POST',
      body: JSON.stringify({ query: 'deps src/b.ts' }),
    });
    assert.equal(okRes.status, 200);
    assert.equal(okRes.headers.get('x-content-type-options'), 'nosniff');
    assert.equal(okRes.headers.get('referrer-policy'), 'no-referrer');
    assert.equal(okRes.headers.get('x-frame-options'), 'DENY');

    // 5. Oversized POST body (> 4 MiB) returns HTTP 413 Payload Too Large cleanly (both chunked and Content-Length).
    const oversizedChunkedStatus = await new Promise((resolve, reject) => {
      const streamState = { stop: false };
      let settled = false;
      const req = request(
        {
          host: '127.0.0.1',
          port,
          path: `/reply?t=${s.token}`,
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            'transfer-encoding': 'chunked',
          },
        },
        res => {
          streamState.stop = true;
          settled = true;
          res.resume();
          resolve(res.statusCode);
        }
      );
      req.on('error', err => {
        streamState.stop = true;
        // When the server sends 413 + Connection: close mid-stream, EPIPE on write is expected; wait for 'response'.
        if (err.code === 'EPIPE' || err.code === 'ECONNRESET') return;
        if (!settled) {
          settled = true;
          reject(err);
        }
      });
      const chunk = Buffer.alloc(64 * 1024, 0x61);
      let sent = 0;
      const writeMore = () => {
        while (!streamState.stop && sent < 5 * 1024 * 1024) {
          sent += chunk.length;
          if (!req.write(chunk)) {
            req.once('drain', writeMore);
            return;
          }
        }
        if (!streamState.stop) req.end();
      };
      writeMore();
    });
    assert.equal(
      oversizedChunkedStatus,
      413,
      'oversized chunked POST body must receive HTTP 413'
    );

    const oversizedFetch = await fetch(new URL(`/reply?t=${s.token}`, s.url), {
      method: 'POST',
      body: 'a'.repeat(4 * 1024 * 1024 + 128),
    });
    assert.equal(
      oversizedFetch.status,
      413,
      'oversized Content-Length POST body must receive HTTP 413'
    );

    // 6. WebSocket upgrade missing Sec-WebSocket-Key returns 400 Bad Request.
    const missingKey = await rawHttp(
      port,
      `GET /ws?t=${s.token} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nOrigin: http://127.0.0.1:${port}\r\n\r\n`
    );
    assert.match(missingKey, /^HTTP\/1\.1 400 /);

    // 7. WebSocket upgrade with invalid version returns 400 Bad Request.
    const badVersion = await rawHttp(
      port,
      `GET /ws?t=${s.token} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 8\r\nSec-WebSocket-Key: ${randomBytes(16).toString('base64')}\r\nOrigin: http://127.0.0.1:${port}\r\n\r\n`
    );
    assert.match(badVersion, /^HTTP\/1\.1 400 /);
  }
);

test(
  'closeServer prevents a queued follow-up refresh from starting after close',
  { timeout: 15000 },
  async t => {
    const f = makeFixture();
    let runs = 0;
    const gate = { releaseFirst: null };
    const refreshRun = async () => {
      runs++;
      if (runs === 1) {
        await new Promise(ok => {
          gate.releaseFirst = ok;
        });
      }
    };
    const s = await startServer({
      out: f.out,
      replay: true,
      open: false,
      refreshRun,
    });
    t.after(() => rmSync(f.dir, { recursive: true, force: true }));

    const first = s.refresh();
    const second = s.refresh();
    while (!gate.releaseFirst) await new Promise(ok => setImmediate(ok));
    const closing = s.close();
    gate.releaseFirst();
    await first.catch(() => {});
    await assert.rejects(second, /closed/i);
    await closing;
    assert.equal(runs, 1, 'queued refresh must not start after closeServer()');
  }
);

test('ws decoder handles large multi-chunk masked frames linearly', () => {
  const got = [];
  const errors = [];
  const feed = decoder({
    onMessage: m => got.push(m),
    onControl: () => {},
    onError: e => errors.push(e.message),
  });
  const payload = Buffer.from('a'.repeat(100_000));
  const key = Buffer.from([0x12, 0x34, 0x56, 0x78]);
  const masked = Buffer.allocUnsafe(payload.length);
  for (let i = 0; i < payload.length; i++) masked[i] = payload[i] ^ key[i & 3];
  const head = Buffer.alloc(10);
  head[0] = 0x81;
  head[1] = 0x80 | 127;
  head.writeBigUInt64BE(BigInt(payload.length), 2);
  const frame = Buffer.concat([head, key, masked]);
  // Feed in 128-byte slices (~800 chunks)
  for (let i = 0; i < frame.length; i += 128) {
    feed(frame.subarray(i, i + 128));
  }
  assert.deepEqual(errors, []);
  assert.equal(got.length, 1);
  assert.equal(got[0].length, 100_000);
});

test(
  'viewer L.log compacts superseded rows events on chunk-reset',
  { timeout: 15000 },
  async t => {
    const { gunzipSync } = await import('node:zlib');
    const { parseFrame } = await import('../src/runtime/ws.ts');
    const f = makeFixture();
    const s = await startServer({ out: f.out, replay: true, open: false });
    t.after(async () => {
      await s.close();
      rmSync(f.dir, { recursive: true, force: true });
    });
    // Emit a rows event for chunk 'repo', then reset chunk 'repo', then emit a new rows event.
    const first = s.emit({
      type: 'rows',
      chunk: 'repo',
      kind: 'files',
      rows: [{ id: 'src/old.ts', kind: 'file' }],
    });
    s.emit({ type: 'chunk-reset', id: 'repo', files: ['src/old.ts'] });
    const latest = s.emit({
      type: 'rows',
      chunk: 'repo',
      kind: 'files',
      rows: [{ id: 'src/new.ts', kind: 'file' }],
    });

    // Reconnect from seq 0 and verify the old rows payload was compacted while the latest remains intact.
    const u = new URL(s.url);
    const events = await new Promise((resolve, reject) => {
      const req = request({
        host: u.hostname,
        port: u.port,
        path: `/ws?t=${u.searchParams.get('t')}`,
        headers: {
          Connection: 'Upgrade',
          Upgrade: 'websocket',
          'Sec-WebSocket-Version': '13',
          'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
          Origin: u.origin,
        },
      });
      req.on('upgrade', (_res, socket, head) => {
        let buf = Buffer.from(head ?? []);
        const got = [];
        const key = randomBytes(4);
        const body = Buffer.from(JSON.stringify({ op: 'hello', since: 0 }));
        const masked = Buffer.from(body.map((b, i) => b ^ key[i & 3]));
        socket.write(
          Buffer.concat([Buffer.from([0x81, 0x80 | body.length]), key, masked])
        );
        socket.on('data', chunk => {
          buf = Buffer.concat([buf, chunk]);
          for (let fr = parseFrame(buf); fr; fr = parseFrame(buf)) {
            buf = buf.subarray(fr.size);
            if (fr.opcode === 2) {
              const batch = JSON.parse(gunzipSync(fr.payload));
              got.push(...batch.events);
              if (got.some(e => e.seq === latest.seq)) {
                socket.destroy();
                resolve(got);
                return;
              }
            }
          }
        });
      });
      req.on('error', reject);
      req.end();
    });

    const replayedFirst = events.find(e => e.seq === first.seq);
    const replayedLatest = events.find(e => e.seq === latest.seq);
    assert.deepEqual(
      replayedFirst.rows,
      [],
      'superseded rows payload is compacted'
    );
    assert.equal(replayedFirst.count, 1, 'row count metadata is preserved');
    assert.deepEqual(replayedLatest.rows, [{ id: 'src/new.ts', kind: 'file' }]);
  }
);

test(
  'CLI mcp runs in-process over stdio and exits cleanly on EOF',
  { timeout: 10000 },
  async () => {
    const child = spawn(
      process.execPath,
      [
        '--input-type=module',
        '-e',
        `import { runGraphCli } from ${JSON.stringify(new URL(cliModule, 'file://').href)}; process.exit(await runGraphCli(['mcp']));`,
      ],
      { stdio: ['pipe', 'pipe', 'pipe'] }
    );
    let stdout = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', d => {
      stdout += d;
    });
    child.stdin.write(
      `${JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'ping' })}\n`
    );
    child.stdin.end();
    const [code] = await new Promise(ok => child.once('exit', (...a) => ok(a)));
    assert.equal(code, 0);
    assert.deepEqual(JSON.parse(stdout.trim()), {
      jsonrpc: '2.0',
      id: 1,
      result: {},
    });
  }
);

test('query_graph uses the explicit enriched export beside a different data.json', async t => {
  const f = makeFixture();
  const c = spawnMcp(f.dir);
  t.after(async () => {
    await stopped(c.child);
    rmSync(f.dir, { recursive: true, force: true });
  });
  const result = join(f.out, 'observations.json');
  const enrichment = {
    revision: 'demo', baseSha256: 'abc', kinds: ['COVERS'],
    providers: [{ format: 'llvm-cov', file: 'sample.json', testId: 'a' }],
    relations: [{ source: 'test:a', relation: 'COVERS', target: 'src/a.ts', path: 'src/a.ts', lines: [1], artifact: 'sample.json' }],
  };
  writeFileSync(result, JSON.stringify({ ...f.data, enrichment }));
  await c.call('initialize', { protocolVersion: '2025-06-18', capabilities: {} });
  const query = refresh => c.call('tools/call', {
    name: 'query_graph', arguments: { result, query: 'evidence src/a.ts', format: 'json', refresh },
  });
  const answer = JSON.parse((await query(false)).result.content[0].text);
  assert.equal(answer.scope.revision, 'demo');
  assert.equal(answer.rows[0].artifact, 'sample.json');
  assert.doesNotMatch(answer.freshness.note, /--refresh/);
  const refused = (await query(true)).result;
  assert.equal(refused.isError, true);
  assert.match(refused.content[0].text, /enrich/i);
  const { openFreshGraph } = await import('../src/runtime/api.ts');
  await assert.rejects(openFreshGraph(result), /enrich/i);
});

test('search discovery can be resumed across CLI and MCP with the exact declaration', async t => {
  const { execFileSync } = await import('node:child_process');
  const f = makeFixture();
  const c = spawnMcp(f.dir);
  t.after(async () => {
    await stopped(c.child);
    rmSync(f.dir, { recursive: true, force: true });
  });
  const declaration = { id: 'src/a.ts#load', file: 'src/a.ts', name: 'load', kind: 'function', line: 1, endLine: 1, params: '(item: Item)', returns: 'Promise<Item>' };
  writeFileSync(join(f.out, 'data.json'), JSON.stringify({ ...f.data, symbols: [declaration] }));
  await c.call('initialize', { protocolVersion: '2025-06-18', capabilities: {} });
  const ask = async query => {
    const { result } = await c.call('tools/call', {
      name: 'query_graph', arguments: { result: f.out, query },
    });
    assert.ok(!result.isError, result.content[0].text);
    return result;
  };
  const cli = query => JSON.parse(execFileSync(process.execPath, [
    join(import.meta.dirname, '../bin/octocode-graph.mjs'), 'query_graph', '--result', f.out, '--query', query, '--json',
  ], { cwd: f.dir, encoding: 'utf8' }));
  const preview = await ask('search load --discovery --tokens 2000');
  const { rows, next } = preview.structuredContent;
  assert.ok(!preview.content[0].text.includes(declaration.params));
  assert.ok(preview.content[0].text.includes(rows[0].detail));
  assert.ok(preview.content[0].text.includes(next.full));
  const detail = cli(rows[0].detail);
  assert.equal(detail.rows[0].params, declaration.params);
  assert.equal(detail.rows[0].returns, declaration.returns);
  const again = cli('search load --discovery');
  const full = await ask(again.next.full);
  assert.equal(full.structuredContent.rows[0].symbol, declaration.id);
  const exact = await ask(again.rows[0].detail);
  assert.ok(exact.content[0].text.includes(declaration.params));
  assert.deepEqual(exact.structuredContent.rows, detail.rows);
});
