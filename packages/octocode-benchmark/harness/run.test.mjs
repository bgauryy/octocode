import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { passPath, runPath } from './lib.mjs';
import { pinVersion, plan, preflight, runAll, session, timingNote } from './run.mjs';
import { roundIn, scratch } from './testing.mjs';

const twoBuilds = dir => ({
  pins: { base: { path: path.join(dir, 'base-bin'), sha256: 'a'.repeat(64) }, cand: { path: path.join(dir, 'cand-bin'), sha256: 'b'.repeat(64) } },
});
const buildArm = pin => ({ kind: 'mcp', pin, instruction: 'Use the tools.', server: { command: 'node', args: ['{repo}/server.js'], env: { NODE_ENV: 'development', OCTOCODE_NATIVE_BIN: '{pin}', OCTOCODE_HOME: '{home}' } } });

test('passes are interleaved: every run of pass n starts before any run of pass n+1, arms of a question side by side', () => {
  const { dir, cleanup } = scratch('plan');
  try {
    const manifest = roundIn(dir, { passes: 3, arms: { 'v20-base': buildArm('base'), 'v20-cand': buildArm('cand'), gh: { kind: 'shell', instruction: 'Use gh.' } }, extra: twoBuilds(dir) });
    const tasks = plan(manifest);
    const arms = Object.keys(manifest.arms);
    assert.equal(tasks.length, manifest.passes * manifest.sets.s.ids.length * arms.length);
    assert.deepEqual(tasks.map(task => task.pass), tasks.map(task => task.pass).toSorted((a, b) => a - b));
    for (let at = 0; at < tasks.length; at += arms.length) {
      const group = tasks.slice(at, at + arms.length);
      assert.equal(new Set(group.map(task => `${task.pass}-${task.id}`)).size, 1);
      assert.deepEqual(group.map(task => task.arm).toSorted(), arms.toSorted());
    }
    // No arm always goes first.
    assert.ok(new Set(tasks.filter((_, at) => at % arms.length === 0).map(task => task.arm)).size > 1);
    assert.ok(plan(manifest, { pass: 2, arms: new Set(['gh']) }).every(task => task.pass === 2 && task.arm === 'gh'));
  } finally {
    cleanup();
  }
});

test('two Octocode arms each start the server with their own pinned binary and home', () => {
  const { dir, cleanup } = scratch('session');
  try {
    const manifest = roundIn(dir, { arms: { 'v20-base': buildArm('base'), 'v20-cand': buildArm('cand'), gh: { kind: 'shell', instruction: 'Use gh.', filters: ['jq'] } }, extra: twoBuilds(dir) });
    const [base, cand, gh] = ['v20-base', 'v20-cand', 'gh'].map(arm => session(manifest, plan(manifest).find(task => task.arm === arm), { scratch: path.join(dir, 'scratch', arm), token: 't', ghReal: '/real/gh', ghBin: path.join(dir, 'bin') }));
    const server = made => made.config.mcpServers.octocode;
    assert.equal(server(base).env.OCTOCODE_NATIVE_BIN, manifest.pins.base.path);
    assert.equal(server(cand).env.OCTOCODE_NATIVE_BIN, manifest.pins.cand.path);
    assert.notEqual(server(base).env.OCTOCODE_HOME, server(cand).env.OCTOCODE_HOME);
    assert.equal(gh.config, undefined);
    assert.equal(gh.env.PATH.split(path.delimiter)[0], path.join(dir, 'bin'));
    assert.ok(gh.args.includes('Bash(gh:*)') && gh.args.includes('Bash(jq:*)'));
    assert.match(base.prompt, /What is Q\d\?\n\n\nUse the tools\.$/);
    for (const made of [base, cand, gh]) {
      assert.ok(!Object.keys(made.env).some(key => key.startsWith('OCTOCODE')));
      assert.ok(made.args.includes('--disable-slash-commands'), 'no skill or slash command reaches the session');
    }
    // Each session has its own TMPDIR inside its own scratch.
    assert.equal(base.env.TMPDIR, path.join(dir, 'scratch', 'v20-base', 'tmp'));
    assert.notEqual(base.env.TMPDIR, cand.env.TMPDIR);
  } finally {
    cleanup();
  }
});

test('a CLI arm runs its pinned binary under the command name, only the listed subcommands, with its own home', () => {
  const { dir, cleanup } = scratch('cli-arm');
  try {
    const cli = { kind: 'shell', command: 'octocode-mcp', pin: 'cand', subcommands: ['--help', 'ghGetFileContent'], instruction: 'Use the CLI.', filters: ['jq'], env: { OCTOCODE_HOME: '{home}', DISABLE_TOOLS: 'artifactSearch' } };
    const manifest = roundIn(dir, { arms: { cli, gh: { kind: 'shell', instruction: 'Use gh.' } }, extra: twoBuilds(dir) });
    const own = path.join(dir, 'scratch', 'cli');
    const made = session(manifest, plan(manifest).find(task => task.arm === 'cli'), { scratch: own, token: 't', ghReal: '/real/gh', ghBin: path.join(dir, 'bin') });
    const bin = made.env.PATH.split(path.delimiter)[0];
    assert.ok(bin.startsWith(`${own}${path.sep}`), "the binary's folder is the session's own");
    assert.deepEqual(made.links, { [path.join(bin, 'octocode-mcp')]: manifest.pins.cand.path });
    for (const allowed of ['Bash(octocode-mcp --help:*)', 'Bash(octocode-mcp ghGetFileContent:*)', 'Bash(jq:*)']) assert.ok(made.args.includes(allowed), allowed);
    assert.ok(!made.args.some(arg => /^Bash\((gh|octocode-mcp):\*\)$/.test(arg)), 'no command runs unlisted subcommands');
    // The host keeps its own HOME (its sign-in lives there); the tool's home is the session's.
    assert.equal(made.env.HOME, process.env.HOME);
    assert.ok(made.home.startsWith(`${own}${path.sep}`));
    assert.equal(made.env.OCTOCODE_HOME, made.home);
    assert.equal(made.env.DISABLE_TOOLS, 'artifactSearch');
    assert.equal(made.env.BENCH_GH_REAL, undefined);
    assert.throws(() => roundIn(dir, { arms: { cli: { ...cli, pin: undefined } } }), /needs "pin"/);
  } finally {
    cleanup();
  }
});

test('preflight refuses a neutral directory that sits under project instructions', () => {
  const { dir, cleanup } = scratch('preflight');
  try {
    const manifest = roundIn(dir, { arms: { gh: { kind: 'shell', instruction: 'Use gh.' } } });
    assert.throws(() => preflight(manifest, plan(manifest), process.execPath), /project instructions/);
  } finally {
    cleanup();
  }
});

test('a warm-up session per arm runs before the round, is stored apart and is not a run', async () => {
  const { dir, cleanup } = scratch('warmup');
  try {
    const host = path.join(dir, 'host.mjs');
    fs.writeFileSync(host, `#!/usr/bin/env node
const prompt = process.argv[process.argv.indexOf('-p') + 1];
console.log(JSON.stringify({ type: 'result', result: 'ok ' + Date.now() + ' ' + prompt.length, num_turns: 1, total_cost_usd: 0.01, usage: {} }));
`);
    fs.chmodSync(host, 0o755);
    const manifest = roundIn(dir, { ids: ['Q1', 'Q2'], extra: { warmup: true } });
    fs.mkdirSync(manifest.neutralCwd, { recursive: true });
    const tasks = plan(manifest);
    const lines = [];
    assert.equal(await runAll(manifest, tasks, { host, token: 't', ghReal: '/real/gh', jobs: 2, log: line => lines.push(line) }), 0);
    const started = file => JSON.parse(fs.readFileSync(file, 'utf8')).started;
    const firstRun = Math.min(...tasks.map(task => started(path.join(runPath(manifest, 1, task.set, task.id, task.arm), 'result.json'))));
    for (const arm of Object.keys(manifest.arms)) {
      const warm = path.join(passPath(manifest, 1), 'warmup', arm, 'result.json');
      assert.ok(fs.existsSync(warm), `${arm} warmed up`);
      assert.ok(started(warm) <= firstRun, `${arm} warmed up before the first run`);
      assert.ok(!fs.existsSync(runPath(manifest, 1, 'warmup', arm, arm)), 'a warm-up is not stored as a run');
    }
    assert.equal(lines.filter(line => line.includes(' warmup ')).length, Object.keys(manifest.arms).length);
    // Nothing left to run: no session, warm-up included.
    lines.length = 0;
    assert.equal(await runAll(manifest, tasks, { host, token: 't', ghReal: '/real/gh', jobs: 2, log: line => lines.push(line) }), 0);
    assert.ok(lines.every(line => line.endsWith(' skip')));
  } finally {
    cleanup();
  }
});

test('a run stores its output, removes its scratch (read-only caches too) and is never overwritten', async () => {
  const { dir, cleanup } = scratch('run');
  try {
    // A stand-in host: writes a read-only module cache into the session home, then prints a result event.
    const host = path.join(dir, 'host.mjs');
    fs.writeFileSync(host, `#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
const args = process.argv.slice(2);
const config = args.includes('--mcp-config') ? JSON.parse(fs.readFileSync(args[args.indexOf('--mcp-config') + 1], 'utf8')) : undefined;
const home = config?.mcpServers.octocode.env.OCTOCODE_HOME;
if (home) {
  const cache = path.join(home, 'go', 'pkg', 'mod', 'm@v1');
  fs.mkdirSync(cache, { recursive: true });
  fs.writeFileSync(path.join(cache, 'f.go'), 'package m');
  fs.chmodSync(cache, 0o555);
}
console.log(JSON.stringify({ type: 'system', subtype: 'init', tools: [] }));
console.log(JSON.stringify({ type: 'result', result: 'answer from ' + process.env.RUN_ID + ' in ' + (home ?? 'no home'), num_turns: 1, total_cost_usd: 0.01, usage: {} }));
// A follow-up turn the host starts on its own after the answer: it must not replace the answer.
console.log(JSON.stringify({ type: 'result', result: 'follow-up', num_turns: 2, total_cost_usd: 0.02, usage: {} }));
`);
    fs.chmodSync(host, 0o755);
    const manifest = roundIn(dir, { passes: 2, ids: ['Q1', 'Q2'] });
    fs.mkdirSync(manifest.neutralCwd, { recursive: true });
    const tasks = plan(manifest);
    const lines = [];
    const context = { host, token: 't', ghReal: '/real/gh', jobs: 3, profiles: { tool: 'debug' }, log: line => lines.push(line) };
    assert.equal(await runAll(manifest, tasks, context), 0);
    assert.equal(lines.length, tasks.length);
    // The test round's scratch folder is the test folder itself: only what the runs put there must be gone.
    for (const made of ['pass-1', 'pass-2', 'bin']) assert.equal(fs.existsSync(path.join(manifest.scratch, made)), false, `${made} is removed after the runs`);
    for (const task of tasks) {
      const out = runPath(manifest, task.pass, task.set, task.id, task.arm);
      assert.ok(out.includes(`${path.sep}pass-${task.pass}${path.sep}runs${path.sep}`));
      const stored = JSON.parse(fs.readFileSync(path.join(out, 'result.json'), 'utf8'));
      assert.equal(stored.rc, 0);
      assert.equal(stored.pass, task.pass);
      assert.match(fs.readFileSync(path.join(out, 'answer.md'), 'utf8'), new RegExp(`answer from p${task.pass}-${task.name} `));
      assert.equal(stored.result.total_cost_usd, 0.01);
      assert.deepEqual(stored.laterResults.map(later => later.result), ['follow-up']);
      if (manifest.arms[task.arm].kind === 'mcp') assert.ok(stored.home.startsWith(manifest.scratch) && !fs.existsSync(stored.home));
      // A debug pin's run is made and kept; its timing is marked not comparable.
      assert.equal(stored.timingComparable, task.arm === 'tool' ? false : undefined, task.arm);
    }
    const kept = runPath(manifest, 1, 's', 'Q1', 'tool');
    fs.writeFileSync(path.join(kept, 'answer.md'), 'stored answer');
    lines.length = 0;
    assert.equal(await runAll(manifest, tasks, context), 0);
    assert.ok(lines.every(line => line.endsWith(' skip')));
    assert.equal(fs.readFileSync(path.join(kept, 'answer.md'), 'utf8'), 'stored answer');
  } finally {
    cleanup();
  }
});

test('a pin names its build profile; a debug pin marks the round timing not comparable', () => {
  const { dir, cleanup } = scratch('profile');
  try {
    // A pin answers `--version --json` with its profile; an older one prints its text line there too,
    // and is told by its bytes (a debug build carries the checks only debug assertions keep).
    const pin = (name, profile, body = '') => {
      const file = path.join(dir, name);
      const json = profile ? `[ "$2" = "--json" ] && echo '{"name":"octocode-mcp","version":"20.0.0+34c4043c","profile":"${profile}"}' && exit 0\n` : '';
      fs.writeFileSync(file, `#!/bin/sh\n${json}echo "octocode-mcp 20.0.0+34c4043c"\n${body}`, { mode: 0o755 });
      return file;
    };
    assert.deepEqual(pinVersion(pin('release-bin', 'release')), { text: 'octocode-mcp 20.0.0+34c4043c', profile: 'release' });
    assert.deepEqual(pinVersion(pin('debug-bin', 'debug')), { text: 'octocode-mcp 20.0.0+34c4043c', profile: 'debug' });
    assert.equal(pinVersion(pin('old-release-bin')).profile, 'release');
    assert.equal(pinVersion(pin('old-debug-bin', undefined, '# unsafe precondition(s) violated\n')).profile, 'debug');
    assert.equal(timingNote({ base: 'release', cand: 'release' }), undefined);
    assert.match(timingNote({ base: 'release', cand: 'debug' }), /not comparable.*cand.*debug/);
  } finally {
    cleanup();
  }
});

test('persistent sessionMode chains --resume across tasks and retryNoAnswer recovers a placeholder end_turn', async () => {
  const { dir, cleanup } = scratch('persistent');
  try {
    const manifest = roundIn(dir, { extra: { sessionMode: 'persistent', retryNoAnswer: true } });
    fs.mkdirSync(manifest.neutralCwd, { recursive: true });
    const countFile = path.join(dir, 'calls.log');
    const host = path.join(dir, 'fake-host.mjs');
    fs.writeFileSync(host, `#!/usr/bin/env node
import fs from 'node:fs';
const args = process.argv.slice(2);
const resumeIdx = args.indexOf('--resume');
const resumed = resumeIdx !== -1 ? args[resumeIdx + 1] : null;
const n = (fs.existsSync(${JSON.stringify(countFile)}) ? fs.readFileSync(${JSON.stringify(countFile)}, 'utf8').trim().split('\\n').filter(Boolean).length : 0) + 1;
fs.appendFileSync(${JSON.stringify(countFile)}, JSON.stringify({ n, resumed, noPersist: args.includes('--no-session-persistence') }) + '\\n');
const sid = resumed ?? 'sess-persistent-1';
const isFirstAttempt = n === 1;
console.log(JSON.stringify({ type: 'system', subtype: 'init', session_id: sid, claude_code_version: '2.1.341' }));
console.log(JSON.stringify({ type: 'assistant', message: { id: 'm1', content: [{ type: 'tool_use', id: 'u1', name: 'mcp__octocode__localSearch', input: {} }], usage: { input_tokens: 100, cache_creation_input_tokens: 0, cache_read_input_tokens: 1000, output_tokens: 50 } } }));
console.log(JSON.stringify({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 'u1', content: 'ok' }] } }));
if (isFirstAttempt) {
  console.log(JSON.stringify({ type: 'result', session_id: sid, num_turns: 2, stop_reason: 'end_turn', total_cost_usd: 0.01, result: 'Now I will write the answer.', usage: { input_tokens: 100, cache_creation_input_tokens: 0, cache_read_input_tokens: 1000, output_tokens: 50 } }));
} else {
  console.log(JSON.stringify({ type: 'result', session_id: sid, num_turns: 2, stop_reason: 'end_turn', total_cost_usd: 0.02, result: 'Full verified answer: ' + 'x'.repeat(420), usage: { input_tokens: 120, cache_creation_input_tokens: 0, cache_read_input_tokens: 1500, output_tokens: 80 } }));
}
`, { mode: 0o755 });
    const tasks = plan(manifest, { arms: new Set(['tool']) });
    const lines = [];
    const failed = await runAll(manifest, tasks, { host, token: 'tok', ghReal: '/usr/bin/true', jobs: 1, log: line => lines.push(line) });
    assert.equal(failed, 0);
    const log = fs.readFileSync(countFile, 'utf8').trim().split('\n').map(l => JSON.parse(l));
    // Call 1 hit noAnswer -> retried as Call 2; Calls 3 and 4 resumed the persistent session for Q2 and Q3.
    assert.equal(log.length, 4);
    assert.equal(log[0].noPersist, false);
    assert.equal(log[0].resumed, null);
    assert.equal(log[2].resumed, 'sess-persistent-1');
    assert.equal(log[3].resumed, 'sess-persistent-1');
    const r1 = JSON.parse(fs.readFileSync(path.join(runPath(manifest, 1, 's', 'Q1', 'tool'), 'result.json'), 'utf8'));
    const r2 = JSON.parse(fs.readFileSync(path.join(runPath(manifest, 1, 's', 'Q2', 'tool'), 'result.json'), 'utf8'));
    assert.equal(r1.retriedNoAnswer, true);
    assert.equal(r1.sessionMode, 'persistent');
    assert.equal(r2.sessionId, 'sess-persistent-1');
  } finally {
    cleanup();
  }
});
