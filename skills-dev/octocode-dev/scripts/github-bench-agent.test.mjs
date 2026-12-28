import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { once } from 'node:events';
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import net from 'node:net';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { drainServer } from '../../../packages/octocode-benchmark/scripts/workers.mjs';

const repo = resolve(import.meta.dirname, '../../..');
const bank = join(repo, 'packages/octocode-benchmark');
const read = file => readFileSync(file, 'utf8');

test('one question per conversation, private tool caches and blind free-form judgments', t => {
  const temp = join(repo, '.octocode/tmp/github-bench');
  mkdirSync(temp, { recursive: true });
  const dir = mkdtempSync(join(temp, 'one-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const server = join(dir, 'octocode-mcp');
  writeFileSync(server, 'test');
  writeFileSync(
    join(dir, 'build.json'),
    JSON.stringify({
      path: server,
      sha256: createHash('sha256').update('test').digest('hex'),
    })
  );
  writeFileSync(join(dir, 'gh'), '#!/bin/sh\necho test-only\n', {
    mode: 0o700,
  });
  writeFileSync(
    join(dir, 'codex'),
    `#!/usr/bin/env node
const fs=process.getBuiltinModule('node:fs');
const args=process.argv.slice(2);
const model=args[args.indexOf('-m')+1];
const system=fs.readFileSync(JSON.parse(args.find(x=>x.startsWith('model_instructions_file=')).split('=')[1]),'utf8');
const prompt=fs.readFileSync(0,'utf8');
const usage={input_tokens:21,cached_input_tokens:3,output_tokens:4};
const turns=[{type:'turn_context',payload:{model}},{type:'event_msg',payload:{type:'token_count',info:{last_token_usage:usage,total_token_usage:usage}}}];
fs.mkdirSync(process.env.CODEX_HOME+'/sessions');
fs.writeFileSync(process.env.CODEX_HOME+'/sessions/rollout-1.jsonl',turns.map(t=>JSON.stringify(t)).join('\\n'));
const zsh=process.env.ZDOTDIR && fs.readFileSync(process.env.ZDOTDIR+'/.zshenv','utf8');
console.error(JSON.stringify({prompt,system,args,zsh,tmp:process.env.TMPDIR,home:process.env.CODEX_HOME,cache:process.env.GH_CACHE_DIR,token:!!process.env.GITHUB_TOKEN}));
console.log(JSON.stringify({type:'item.completed',item:{type:'agent_message',text:'Free-form reply from '+model}}));
console.log(JSON.stringify({type:'turn.completed',usage}));
`,
    { mode: 0o700 }
  );
  function run(model, arm, id, ...answers) {
    const proc = spawnSync(
      process.execPath,
      [join(bank, 'scripts/agent.mjs'), dir, model, arm, id, ...answers],
      {
        env: { PATH: `${dir}:${process.env.PATH}`, HOME: dir, USER: 'test' },
        encoding: 'utf8',
      }
    );
    assert.equal(proc.status, 0, proc.stderr);
    const root = join(dir, model, arm, id);
    const reply = join(root, 'answer.md');
    assert.equal(read(reply), `Free-form reply from ${model}`);
    const meta = JSON.parse(read(join(root, 'metrics.json')));
    assert.equal(
      meta.firstFresh,
      meta.usage.input_tokens - meta.usage.cached_input_tokens
    );
    return { ...JSON.parse(read(join(root, 'stderr'))), reply };
  }
  const id = 'G03';
  const gh = run('research', 'gh', id),
    mcp = run('research', 'v20', id);
  const next = run('research', 'gh', 'G04');
  assert.match(gh.zsh, /unsetopt BG_NICE/);
  assert.equal(mcp.zsh, undefined);
  assert.equal(gh.cache, next.cache);
  assert.notEqual(gh.home, next.home);
  for (const lane of [gh, mcp])
    assert.ok(!lane.home.startsWith(`${lane.tmp}/`));
  assert.notEqual(gh.cache, mcp.cache);
  const installed = join(dir, 'research', 'v20', 'cache', 'octocode-mcp');
  assert.equal(read(installed), read(server));
  // A hard link preserves the executable identity used by the Unix worker.
  if (process.platform !== 'win32')
    assert.notEqual(statSync(installed).ino, statSync(server).ino);
  assert.equal(gh.prompt.replace('gh CLI', 'Octocode MCP'), mcp.prompt);
  for (const r of [gh, mcp]) {
    assert.ok(r.system.startsWith(read(join(bank, 'instructions/system.md'))));
    assert.ok(r.prompt.includes(read(join(bank, `questions/${id}.md`)).trim()));
    assert.ok(!r.prompt.includes(read(join(bank, 'questions/G04.md')).trim()));
    assert.ok(!r.prompt.includes('sourceChecks'));
    assert.ok(!r.args.includes('resume'));
  }
  assert.ok(
    gh.args.includes('mcp_servers={}') && !gh.args.includes('shell_tool')
  );
  assert.ok(
    mcp.args.includes('shell_tool') &&
      mcp.args.some(s => s.startsWith('mcp_servers.source='))
  );
  const judge = run('review', 'judge', id, gh.reply, mcp.reply);
  assert.ok(
    !judge.token &&
      judge.args.includes('shell_tool') &&
      judge.args.includes('mcp_servers={}')
  );
  assert.equal(judge.system, read(join(bank, 'instructions/judge.md')));
  const pair = JSON.parse(judge.prompt);
  assert.ok(
    pair.sourceChecks.startsWith(`${id}\n`) &&
      !pair.sourceChecks.includes('## G04')
  );
  assert.deepEqual([pair.X, pair.Y], [read(gh.reply), read(mcp.reply)]);
  assert.ok(!judge.prompt.includes(dir));
  assert.throws(() => run('research', 'gh', id), /EEXIST/);
});

test('AGY grants literal gh prefixes on first attempt and keeps the MCP shell closed', t => {
  const temp = join(repo, '.octocode/tmp/github-bench');
  mkdirSync(temp, { recursive: true });
  const dir = mkdtempSync(join(temp, 'agy-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const server = join(dir, 'octocode-mcp');
  writeFileSync(server, 'test');
  writeFileSync(
    join(dir, 'build.json'),
    JSON.stringify({
      path: server,
      sha256: createHash('sha256').update('test').digest('hex'),
    })
  );
  writeFileSync(join(dir, 'gh'), '#!/bin/sh\necho test-only\n', {
    mode: 0o700,
  });
  writeFileSync(
    join(dir, 'agy'),
    `#!/usr/bin/env node
const args=process.argv.slice(2);
const settings=JSON.parse(args[args.indexOf('--settings')+1]);
const model=args[args.indexOf('--model')+1];
const usage={input_tokens:4,output_tokens:2,cache_read_tokens:17,total_tokens:6};
console.error(JSON.stringify({settings,args,cache:process.env.GH_CACHE_DIR}));
console.log(JSON.stringify({init:{model}}));
console.log(JSON.stringify({step_update:{state:'DONE',usage}}));
console.log(JSON.stringify({result:{status:'SUCCESS',response:'reply',usage}}));
`,
    { mode: 0o700 }
  );
  function run(arm) {
    const model = 'gemini-test';
    const proc = spawnSync(
      process.execPath,
      [join(bank, 'scripts/agent.mjs'), dir, model, arm, 'G01'],
      {
        env: { PATH: `${dir}:${process.env.PATH}`, HOME: dir, USER: 'test' },
        encoding: 'utf8',
      }
    );
    assert.equal(proc.status, 0, proc.stderr);
    const root = join(dir, model, arm, 'G01');
    const { settings, args, cache } = JSON.parse(read(join(root, 'stderr')));
    assert.ok(!args.includes('--dangerously-skip-permissions'));
    const [request] = JSON.parse(read(join(root, 'requests.json')));
    assert.ok(request.cache_read_tokens > request.input_tokens);
    return { settings, cache };
  }
  const { settings, cache } = run('gh');
  assert.equal(settings.agentMode, '');
  assert.equal(settings.toolPermission, 'request-review');
  const { allow, deny } = settings.permissions;
  assert.ok(deny.includes('mcp(*)'));
  assert.ok(allow.includes(`write_file(${resolve(cache, '..')})`));
  assert.ok(!allow.some(rule => rule.includes('*')));
  for (const op of [
    'gh api',
    'gh repo list',
    'gh repo view',
    'gh run view',
    'gh search',
    'npm view',
    'nl',
    'echo',
  ]) {
    assert.ok(allow.includes(`command(${op})`), op);
  }
  const mcp = run('v20').settings.permissions;
  assert.ok(mcp.deny.includes('command(*)'));
  assert.deepEqual(mcp.allow, ['mcp(source:*)']);
});

test('aborted session waits for child shutdown before removing private job dir and preserves metrics', t => {
  const temp = join(repo, '.octocode/tmp/github-bench');
  mkdirSync(temp, { recursive: true });
  const dir = mkdtempSync(join(temp, 'abort-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const server = join(dir, 'octocode-mcp');
  writeFileSync(server, 'test');
  writeFileSync(
    join(dir, 'build.json'),
    JSON.stringify({
      path: server,
      sha256: createHash('sha256').update('test').digest('hex'),
    })
  );
  writeFileSync(join(dir, 'gh'), '#!/bin/sh\necho test-only\n', {
    mode: 0o700,
  });
  const q1 = join(dir, 'Q1.md');
  writeFileSync(q1, '# Q1\nTest question.\n');
  writeFileSync(
    join(dir, 'codex'),
    `#!/usr/bin/env node
const fs = process.getBuiltinModule('node:fs');
const rl = process.getBuiltinModule('node:readline');
process.on('SIGTERM', () => {
  setTimeout(() => {
    fs.mkdirSync(process.env.CODEX_HOME + '/sessions', { recursive: true });
    fs.writeFileSync(process.env.CODEX_HOME + '/sessions/late.jsonl', '{}\\n');
    process.exit(0);
  }, 40);
});
for await (const line of rl.createInterface({ input: process.stdin })) {
  const msg = JSON.parse(line);
  if (msg.method === 'initialize') {
    console.log(JSON.stringify({ id: msg.id, result: {} }));
  } else if (msg.method === 'thread/start') {
    console.log(JSON.stringify({ id: msg.id, result: { model: msg.params.model, thread: { id: 't1' } } }));
  } else if (msg.method === 'turn/start') {
    console.log(JSON.stringify({ id: msg.id, result: { turn: { id: 'u1' } } }));
    console.log(JSON.stringify({ method: 'turn/completed', params: { turn: { id: 'u1', status: 'failed' } } }));
  }
}
`,
    { mode: 0o700 }
  );
  const proc = spawnSync(
    process.execPath,
    [join(bank, 'scripts/agent.mjs'), dir, 'research', 'v20', '--session', q1],
    {
      env: { PATH: `${dir}:${process.env.PATH}`, HOME: dir, USER: 'test' },
      encoding: 'utf8',
    }
  );
  assert.notEqual(proc.status, 0);
  assert.match(proc.stderr, /Incomplete turn Q1/);
  assert.doesNotMatch(proc.stderr, /ENOTEMPTY/);
  const sessionDir = join(dir, 'research', 'v20', 'session');
  assert.ok(
    !readdirSync(sessionDir).some(entry => entry.startsWith('private-'))
  );
  const meta = JSON.parse(read(join(sessionDir, 'metrics.json')));
  assert.equal(meta.completed, false);
  assert.equal(typeof meta.wallMs, 'number');
});

test(
  'drainServer stops only the exact private benchmark worker and requires acknowledgement',
  { skip: process.platform === 'win32' },
  async t => {
    // Like the native socket tests, keep the socket independent of checkout depth.
    const scratch = join(homedir(), '.octocode/tmp');
    mkdirSync(scratch, { recursive: true, mode: 0o700 });
    const root = mkdtempSync(join(scratch, 'worker-'));
    t.after(() => rmSync(root, { recursive: true, force: true }));
    const bin = join(root, 'octocode-mcp');
    const sibling = join(root, 'octocode-mcp-other');
    writeFileSync(bin, 'fixture', { mode: 0o755 });
    writeFileSync(sibling, 'fixture', { mode: 0o755 });
    const dir = join(root, `octocode-${process.getuid()}`);
    mkdirSync(dir, { mode: 0o700 });
    const requests = [];
    async function listen(key, reply) {
      const socket = join(dir, `serve-${key.repeat(16)}.sock`);
      const server = net.createServer(client =>
        client.once('data', payload => {
          requests.push([key, JSON.parse(payload)]);
          client.end(reply);
        })
      );
      server.listen(socket);
      await once(server, 'listening');
      t.after(() => server.close());
      return socket;
    }
    const mine = await listen(
      'a',
      '{"draining":1}\n{"alive":true}\n{"stopped":true}\n'
    );
    const other = await listen('b', '{"stopped":true}\n');
    const incomplete = await listen('c', '{"draining":1}\n');
    await drainServer(bin, [
      `${sibling} serve --socket ${other}`,
      `sh -c ${bin} serve --socket ${other}`,
      `${bin} serve --socket ${mine}`,
      `${bin} serve --socket ${join(dir, `serve-${'d'.repeat(16)}.sock`)}`,
    ]);
    assert.deepEqual(requests, [['a', { stop: true, drain: true }]]);
    await assert.rejects(
      drainServer(bin, [`${bin} serve --socket ${incomplete}`]),
      /acknowledg/
    );
  }
);

test('octocode RPC host isolates MCP/gh sessions, reconciles cached input, and blinds judges', t => {
  const temp = join(repo, '.octocode/tmp/github-bench');
  mkdirSync(temp, { recursive: true });
  const dir = mkdtempSync(join(temp, 'octo-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const server = join(dir, 'octocode-mcp');
  writeFileSync(server, 'test');
  writeFileSync(
    join(dir, 'build.json'),
    JSON.stringify({
      path: server,
      sha256: createHash('sha256').update('test').digest('hex'),
    })
  );
  writeFileSync(join(dir, 'gh'), '#!/bin/sh\necho test-only\n', {
    mode: 0o700,
  });
  const q1 = join(dir, 'Q1.md');
  const q2 = join(dir, 'Q2.md');
  writeFileSync(q1, '# Q1\nFirst question.\n');
  writeFileSync(q2, '# Q2\nSecond question.\n');
  writeFileSync(
    join(dir, 'octocode'),
    `#!/usr/bin/env node
const fs = process.getBuiltinModule('node:fs');
const rl = process.getBuiltinModule('node:readline');
const args = process.argv.slice(2);
const modelArg = args[args.indexOf('--model') + 1];
const [fullId, thinkingLevel = 'medium'] = modelArg.split(':');
const [provider, id] = fullId.split('/');
const mcpFile = process.env.OCTOCODE_CODING_AGENT_DIR + '/mcp.json';
const mcp = fs.existsSync(mcpFile) ? JSON.parse(fs.readFileSync(mcpFile, 'utf8')) : null;
console.error(JSON.stringify({ args, mcp, disableDefaultMcp: process.env.OCTOCODE_MCP }));
console.log(JSON.stringify({ type: 'rpc_ready', protocolVersion: 1, version: '1.3.0', sessionId: 's1' }));
let turnNum = 0;
for await (const line of rl.createInterface({ input: process.stdin })) {
  const cmd = JSON.parse(line);
  if (cmd.type === 'get_state') {
    console.log(JSON.stringify({ type: 'response', id: cmd.id, command: 'get_state', success: true, data: { model: { provider, id }, thinkingLevel } }));
  } else if (cmd.type === 'prompt') {
    turnNum++;
    if (args.includes('bash')) {
      console.log(JSON.stringify({ type: 'tool_execution_start', toolCallId: 'c1', toolName: 'bash', args: { command: 'gh api repos/o/r' } }));
      console.log(JSON.stringify({ type: 'tool_execution_end', toolCallId: 'c1', toolName: 'bash', isError: false, result: { details: { output: '{"full_name":"o/r"}\\n', exitCode: 0 } } }));
    } else if (args.includes('mcp__source__*')) {
      console.log(JSON.stringify({ type: 'tool_execution_start', toolCallId: 'c2', toolName: 'mcp__source__ghGetFileContent', args: { queries: [{ owner: 'o', repo: 'r', path: 'a.ts', view: 'auto' }] } }));
      const fullJson = JSON.stringify({ data: { commitSha: 'a'.repeat(40), minified: true, content: '1:export const x = 1;' } });
      console.log(JSON.stringify({ type: 'tool_execution_end', toolCallId: 'c2', toolName: 'mcp__source__ghGetFileContent', isError: false, result: { content: [{ type: 'text', text: fullJson.slice(0, 10) + '\\n[Output trimmed]' }], structuredContent: { isError: false, content: [{ type: 'text', text: fullJson }] } } }));
    }
    const usage = turnNum === 1
      ? { input: 200, cacheRead: 0, cacheWrite: 0, output: 25 }
      : { input: 50, cacheRead: 180, cacheWrite: 0, output: 15 };
    const text = args.includes('--no-tools')
      ? JSON.stringify({ X: { quality: 9, depth: 4, supported: true }, Y: { quality: 10, depth: 4, supported: true }, notes: 'ok' })
      : 'Answer ' + cmd.id;
    console.log(JSON.stringify({ type: 'message_end', message: { role: 'assistant', usage, content: [{ type: 'text', text }] } }));
    console.log(JSON.stringify({ type: 'response', id: cmd.id, command: 'prompt', success: true, data: { disposition: 'started', outcome: { status: 'completed', usage } } }));
  }
}
`,
    { mode: 0o700 }
  );
  function execArm(...cliArgs) {
    const proc = spawnSync(
      process.execPath,
      [join(bank, 'scripts/agent.mjs'), dir, ...cliArgs],
      {
        env: { PATH: `${dir}:${process.env.PATH}`, HOME: dir, USER: 'test' },
        encoding: 'utf8',
      }
    );
    assert.equal(proc.status, 0, proc.stderr);
  }
  const spec = 'gemini-custom/gemini-4-carbon:low';
  const slug = 'gemini-custom__gemini-4-carbon-low';
  execArm(spec, 'gh', '--session', q1, q2);
  execArm(spec, 'v20', '--session', q1, q2);
  const questionsSha256 = createHash('sha256')
    .update(
      JSON.stringify([
        { id: 'Q1', text: read(q1) },
        { id: 'Q2', text: read(q2) },
      ])
    )
    .digest('hex');
  for (const arm of ['gh', 'v20']) {
    const metrics = JSON.parse(
      read(join(dir, slug, arm, 'session', 'metrics.json'))
    );
    assert.equal(metrics.questionsSha256, questionsSha256);
    assert.equal(metrics.agentVersion, '1.3.0');
    if (arm === 'v20')
      assert.equal(
        metrics.nativeSha256,
        createHash('sha256').update('test').digest('hex')
      );
  }
  const v20Err = JSON.parse(read(join(dir, slug, 'v20', 'session', 'stderr')));
  assert.equal(v20Err.disableDefaultMcp, '0');
  assert.equal(v20Err.mcp.mcpServers.source.exposure, 'direct');
  assert.ok(v20Err.args.includes('--no-builtin-tools'));
  assert.ok(v20Err.args.includes('--no-context-files'));
  const gh1 = JSON.parse(read(join(dir, slug, 'gh', 'session', 'Q1.json')));
  assert.equal(gh1.actions.length, 1);
  assert.equal(gh1.actions[0].errors, 0);
  const t2 = JSON.parse(read(join(dir, slug, 'v20', 'session', 'Q2.json')));
  assert.equal(t2.input, 230);
  assert.equal(t2.cached, 180);
  assert.equal(t2.uncached, 50);
  assert.equal(t2.actions.length, 1);
  assert.equal(t2.actions[0].tool, 'ghGetFileContent');
  assert.equal(t2.actions[0].errors, 0);
  assert.ok(t2.actions[0].bytes > t2.actions[0].deliveredBytes);
  assert.equal(t2.actions[0].trimmed, true);
  assert.equal(t2.overlap.autoView, 1);
  assert.equal(t2.overlap.minified, 1);

  execArm(
    'gemini-custom/gemini-4-neon:low',
    'judge',
    'G03',
    join(dir, slug, 'gh', 'session', 'Q1.md'),
    join(dir, slug, 'v20', 'session', 'Q1.md')
  );
  const judgeMeta = JSON.parse(
    read(
      join(
        dir,
        'gemini-custom__gemini-4-neon-low',
        'judge',
        'G03',
        'metrics.json'
      )
    )
  );
  assert.equal(judgeMeta.completed, true);
  assert.equal(judgeMeta.actions.length, 0);
});

test('RPC usage cannot turn missing or inconsistent model counters into zero cost', async () => {
  const { requestCounters } =
    await import('../../../packages/octocode-benchmark/scripts/octocode.mjs');
  const good = { input: 10, output: 2, cacheRead: 3, cacheWrite: 1 };
  for (const usage of [
    undefined,
    {},
    { ...good, output: null },
    { ...good, cacheRead: -1 },
    { ...good, input: -1 },
    { ...good, cacheWrite: 0.5 },
  ]) {
    assert.throws(() => requestCounters(usage), /request counters/i);
  }
  assert.deepEqual(requestCounters(good), { input: 14, cached: 3, output: 2 });
});
