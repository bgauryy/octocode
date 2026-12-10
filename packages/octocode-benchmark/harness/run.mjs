#!/usr/bin/env node
// Runs a round: one fresh host session per pass, question and arm, as the round manifest describes.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import {
  HarnessError, checkPins, cli, fill, isMain, loadManifest, parseArgs, passPath, pool, questionText, questions, realGh, removeTree,
  removeTreeAndEmptyParents, runChild, runName, runPath, sessionEnv, stopSessionProcesses, wrapperBin,
} from './lib.mjs';

// The one test of a dev-profile build's bytes, shared with binary staging.
const { isDebugBuild } = createRequire(import.meta.url)('../../octocode-native/scripts/stage-binary.cjs');

const HELP = `Usage: node packages/octocode-benchmark/harness/run.mjs <round manifest> [options]

Starts one fresh session per pass, question and arm. Passes are interleaved: every arm answers pass 1 of every
question before any arm starts pass 2, and inside a pass the arms of one question run next to each other, in an
order that rotates per question. A run whose result.json exists is skipped, never overwritten.

  --pass N           only this pass
  --only A,B         only these questions (<set>-<id>, e.g. gh-Q1)
  --arms A,B         only these arms
  --jobs N           sessions at a time (default: the manifest's "jobs")
  --session-mode M   "isolated" (fresh session per question) or "persistent" (one agent per arm, task by task via --resume)
  --dry-run          print the ordered plan and the preflight result; start no session

Output: <campaign>/<pass dir>/runs/<set>-<id>-<arm>/{prompt.md, transcript.jsonl, answer.md, result.json}, a line
per run in <campaign>/<pass dir>/run.log, and gh-log.jsonl for shell arms. Per-run scratch (session home, MCP
config) lives under .octocode/tmp/<round>/ and is removed when the run ends.
Exit codes: 0 every run produced a result; 1 a run failed; 2 bad input or a failed preflight.`;

/** Every run of the round in start order: pass, then question, then arm (rotated per question and pass). */
export function plan(manifest, { pass, only, arms } = {}) {
  const tasks = [];
  const passes = pass === undefined ? Array.from({ length: manifest.passes }, (_, i) => i + 1) : [pass];
  for (const n of passes) {
    questions(manifest).forEach((question, at) => {
      if (only && !only.has(question.name)) return;
      const turn = (at + n - 1) % Math.max(1, question.arms.length);
      for (const arm of [...question.arms.slice(turn), ...question.arms.slice(0, turn)]) {
        if (arms && !arms.has(arm)) continue;
        tasks.push({ pass: n, set: question.set, id: question.id, arm, file: question.file, name: runName(question.set, question.id, arm) });
      }
    });
  }
  return tasks;
}

/** What a warm-up session asks: any short reply; it only has to send the arm's tools and system prompt once. */
export const WARMUP_PROMPT = 'Reply with the one word: ready.';

/** True when a session ended at end_turn with a short (<400 B) placeholder and no thinking after its last tool reply. */
export function isNoAnswer(answer, stopReason, stdout) {
  if (Buffer.byteLength(answer ?? '', 'utf8') >= 400 || stopReason !== 'end_turn') return false;
  let sawToolResult = false;
  let thinkingAfterTool = false;
  for (const line of (stdout ?? '').split('\n')) {
    let event;
    try {
      event = JSON.parse(line);
    } catch {
      continue;
    }
    const content = event?.message?.content;
    if (!Array.isArray(content)) continue;
    if (event.type === 'user' && content.some(block => block?.type === 'tool_result')) {
      sawToolResult = true;
      thinkingAfterTool = false;
    } else if (event.type === 'assistant' && sawToolResult && content.some(block => block?.type === 'thinking' && (block.thinking?.length ?? 0) > 0)) {
      thinkingAfterTool = true;
    }
  }
  return sawToolResult && !thinkingAfterTool;
}

/** The host command line and environment for one run. */
export function session(manifest, task, { scratch, token, ghReal, ghBin, persistent = false, resumeSessionId } = {}) {
  const arm = manifest.arms[task.arm];
  const prompt = task.prompt ?? `${questionText(task.file, { clones: manifest.clones })}\n\n${arm.instruction}`;
  // Its own temporary folder: nothing a server or tool leaves in TMPDIR (sockets, caches) is shared between sessions.
  const env = { ...sessionEnv(), GITHUB_TOKEN: token, RUN_ID: `p${task.pass}-${task.name}`, TMPDIR: path.join(scratch, 'tmp') };
  // No skills or slash commands: the session's context is the question, the instruction and its arm's tools.
  const args = ['-p', prompt, '--model', manifest.models.runner, '--setting-sources', ''];
  if (resumeSessionId) args.push('--resume', resumeSessionId);
  else if (!persistent) args.push('--no-session-persistence');
  args.push('--disable-slash-commands', '--output-format', 'stream-json', '--verbose');
  const pin = arm.pin === undefined ? undefined : manifest.pins[arm.pin].path;
  let config;
  let home;
  let links;
  let owned = {};
  if (arm.kind === 'shell') {
    if (arm.command === 'gh') {
      env.PATH = `${ghBin}${path.delimiter}${env.PATH}`;
      env.BENCH_GH_REAL = ghReal;
      env.BENCH_GH_LOG = path.join(passPath(manifest, task.pass), 'gh-log.jsonl');
    } else {
      // The pinned binary under the command's name, on a PATH folder of the session's own, and a home of its own
      // for what the tool keeps (its daemon, caches). The host keeps its own HOME: its sign-in lives there.
      const bin = path.join(scratch, 'bin');
      links = { [path.join(bin, arm.command)]: pin };
      env.PATH = `${bin}${path.delimiter}${env.PATH}`;
      home = path.join(scratch, 'home');
    }
    owned = fill(arm.env ?? {}, manifest, { home, pin });
    Object.assign(env, owned);
    const allowed = (arm.subcommands ?? ['']).map(sub => `Bash(${`${arm.command} ${sub}`.trim()}:*)`);
    args.push('--strict-mcp-config', '--tools', 'Bash', '--allowedTools', ...allowed, ...arm.filters.map(filter => `Bash(${filter}:*)`));
  } else {
    home = path.join(scratch, 'home');
    config = { mcpServers: { octocode: fill({ command: arm.server.command, args: arm.server.args ?? [], env: arm.server.env ?? {} }, manifest, { home, pin }) } };
    owned = config.mcpServers.octocode.env;
    // toolSearch: the host keeps its tool search, so MCP schemas load on demand instead of all upfront.
    args.push('--mcp-config', path.join(scratch, 'mcp.json'), '--strict-mcp-config', '--tools', arm.toolSearch ? 'ToolSearch' : '', '--allowedTools', 'mcp__octocode', ...(arm.toolSearch ? ['ToolSearch'] : []));
  }
  // What marks the processes this session starts: its TMPDIR, and each variable that points at its home.
  const marks = { TMPDIR: env.TMPDIR, ...Object.fromEntries(Object.entries(owned).filter(([, value]) => home !== undefined && value === home)) };
  return { prompt, env, args, config, home, links, marks };
}

async function runOne(manifest, task, context, { out = runPath(manifest, task.pass, task.set, task.id, task.arm), resume = true, persistent = false, sharedScratch, resumeSessionId, cleanup = true } = {}) {
  if (resume && fs.existsSync(path.join(out, 'result.json'))) return { task, status: 'skip', ok: true };
  const scratch = sharedScratch ?? path.join(manifest.scratch, `pass-${task.pass}`, task.name);
  if (!sharedScratch) removeTree(scratch);
  removeTree(out);
  fs.mkdirSync(out, { recursive: true });
  fs.mkdirSync(scratch, { recursive: true });
  const { prompt, env, args, config, home, links, marks } = session(manifest, task, { ...context, scratch, persistent, resumeSessionId });
  fs.mkdirSync(env.TMPDIR, { recursive: true });
  if (home) fs.mkdirSync(home, { recursive: true });
  for (const [link, target] of Object.entries(links ?? {})) {
    fs.mkdirSync(path.dirname(link), { recursive: true });
    if (!fs.existsSync(link)) fs.symlinkSync(target, link);
  }
  if (config) fs.writeFileSync(path.join(scratch, 'mcp.json'), JSON.stringify(config));
  fs.writeFileSync(path.join(out, 'prompt.md'), prompt);
  const execute = async runArgs => {
    const started = Date.now();
    const ran = await runChild(context.host, runArgs, { cwd: manifest.neutralCwd, env, timeoutMs: manifest.timeouts.runSeconds * 1000 });
    const wall = Math.round((Date.now() - started) / 100) / 10;
    const results = [];
    let sessionId;
    for (const line of ran.stdout.split('\n')) {
      try {
        const event = JSON.parse(line);
        if (!sessionId && typeof event?.session_id === 'string') sessionId = event.session_id;
        if (event?.type === 'result') results.push(event);
      } catch {
        // not an event line
      }
    }
    return { ran, wall, started, results, sessionId };
  };
  let attempt;
  let retriedNoAnswer = false;
  try {
    attempt = await execute(args);
    const firstResult = attempt.results[0];
    if (manifest.retryNoAnswer && task.set !== 'warmup' && attempt.ran.code === 0 && firstResult && isNoAnswer(firstResult.result ?? '', firstResult.stop_reason, attempt.ran.stdout)) {
      retriedNoAnswer = true;
      attempt = await execute(args);
    }
  } finally {
    if (cleanup) {
      // What the session left running under its private HOME and TMPDIR (v20's idle daemon, its language servers)
      // stops before its folder goes: they write there, and nothing after the session reads them.
      await stopSessionProcesses(marks);
      removeTreeAndEmptyParents(scratch, manifest.scratch);
    }
  }
  const { ran, wall, started, results, sessionId } = attempt;
  fs.writeFileSync(path.join(out, 'transcript.jsonl'), ran.stdout);
  if (ran.stderr) fs.writeFileSync(path.join(out, 'stderr.txt'), ran.timedOut ? 'timeout' : ran.stderr);
  const [result, ...later] = results;
  const { result: answer = '', ...rest } = result ?? {};
  fs.writeFileSync(path.join(out, 'answer.md'), answer ?? '');
  const arm = manifest.arms[task.arm];
  // A debug pin's wall time is pessimistic: the record says so beside it.
  const profile = context.profiles?.[task.arm];
  const timing = profile ? { profile, ...(profile === 'debug' ? { timingComparable: false } : {}) } : {};
  const record = {
    rc: ran.code, wall_s: wall, ...timing, started: started / 1000, pass: task.pass, arm: task.arm,
    pin: arm.pin === undefined ? undefined : manifest.pins[arm.pin], home, result: rest,
    ...(persistent ? { sessionMode: 'persistent', sessionId } : {}),
    ...(retriedNoAnswer ? { retriedNoAnswer: true } : {}),
    ...(later.length ? { laterResults: later } : {}),
  };
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(record));
  return {
    task, ok: ran.code === 0 && Boolean(result), sessionId, marks, scratch,
    status: `rc=${ran.code} wall=${wall}s turns=${result?.num_turns} cost=${result?.total_cost_usd}${retriedNoAnswer ? ' retried-no-answer' : ''}`,
  };
}

/**
 * A pinned binary's `--version` line and its build profile: `--version --json` names it
 * (`"profile": "debug"` for a `build:dev` build). A pin from before that prints its text line there
 * too, and is told by its bytes, as staging tells a dev build (`isDebugBuild`).
 */
export function pinVersion(pin) {
  const ran = spawnSync(pin, ['--version'], { encoding: 'utf8' });
  if (ran.error || ran.status !== 0) throw new HarnessError(`${pin} --version failed: ${ran.error?.message ?? ran.stderr}`);
  const text = ran.stdout.trim();
  let profile;
  try {
    profile = JSON.parse(spawnSync(pin, ['--version', '--json'], { encoding: 'utf8' }).stdout).profile;
  } catch {
    profile = undefined;
  }
  if (profile !== 'debug' && profile !== 'release') profile = isDebugBuild(fs.readFileSync(pin)) ? 'debug' : 'release';
  return { text, profile };
}

/**
 * The line a round prints when an arm's pin is a debug build: its wall times are pessimistic
 * (unoptimized code), so timing columns are not comparable to a release arm's; tokens and
 * answers are unaffected. `undefined` when every pin is a release build.
 */
export function timingNote(profiles) {
  const debug = Object.entries(profiles).filter(([, profile]) => profile === 'debug').map(([arm]) => arm);
  if (!debug.length) return undefined;
  return `timing not comparable: ${debug.join(', ')} ${debug.length > 1 ? 'run debug builds' : 'runs a debug build'} (wall times pessimistic; tokens and answers unaffected)`;
}

/** Checks everything a round depends on before the first session; throws on the first failure. */
export function preflight(manifest, tasks, host) {
  const arms = [...new Set(tasks.map(task => task.arm))].map(name => manifest.arms[name]);
  if (!manifest.models.runner) throw new HarnessError('round manifest: "models.runner" is missing');
  checkPins(manifest, [...new Set(arms.map(arm => arm.pin).filter(Boolean))]);
  for (const task of tasks) if (!fs.existsSync(task.file)) throw new HarnessError(`question file ${task.file} does not exist`);
  fs.mkdirSync(manifest.neutralCwd, { recursive: true });
  for (let at = manifest.neutralCwd; ; at = path.dirname(at)) {
    for (const name of ['CLAUDE.md', 'AGENTS.md']) {
      if (fs.existsSync(path.join(at, name))) throw new HarnessError(`neutralCwd ${manifest.neutralCwd} is under ${path.join(at, name)}: sessions would start with project instructions`);
    }
    if (at === path.dirname(at)) break;
  }
  if (fs.readdirSync(manifest.neutralCwd).length) throw new HarnessError(`neutralCwd ${manifest.neutralCwd} is not empty`);
  const version = spawnSync(host, ['--version'], { encoding: 'utf8' });
  if (version.error || version.status !== 0) throw new HarnessError(`host "${host} --version" failed: ${version.error?.message ?? version.stderr}`);
  const ghReal = realGh();
  const token = spawnSync(ghReal, ['auth', 'token'], { encoding: 'utf8' });
  if (token.status !== 0 || !token.stdout.trim()) throw new HarnessError(`"${ghReal} auth token" returned no token: run gh auth login`);
  const versions = { host: version.stdout.trim(), gh: spawnSync(ghReal, ['--version'], { encoding: 'utf8' }).stdout.split('\n')[0] };
  const profiles = {};
  for (const arm of arms) {
    if (arm.kind !== 'mcp') continue;
    const pin = arm.pin === undefined ? undefined : manifest.pins[arm.pin].path;
    const server = fill(arm.server, manifest, { home: path.join(manifest.scratch, 'preflight-home'), pin });
    for (const arg of server.args ?? []) {
      if (path.isAbsolute(arg) && !fs.existsSync(arg)) throw new HarnessError(`arm "${arm.name}": ${arg} does not exist (build or install it first)`);
    }
    if (pin) {
      let ran;
      try {
        ran = pinVersion(pin);
      } catch (error) {
        throw new HarnessError(`arm "${arm.name}": ${error.message}`);
      }
      versions[arm.name] = `${ran.text} (${ran.profile}) sha256 ${manifest.pins[arm.pin].sha256}`;
      profiles[arm.name] = ran.profile;
    }
  }
  return { ghReal, token: token.stdout.trim(), versions, profiles };
}

export async function main(argv) {
  const { options, positional } = parseArgs(argv, { flags: ['--dry-run'], values: ['--pass', '--only', '--arms', '--jobs', '--session-mode'] });
  if (positional.length !== 1) throw new HarnessError('pass one round manifest (see --help)');
  const manifest = loadManifest(positional[0]);
  if (options['session-mode'] !== undefined) {
    if (!['isolated', 'persistent'].includes(options['session-mode'])) throw new HarnessError('--session-mode must be "isolated" or "persistent"');
    manifest.sessionMode = options['session-mode'];
  }
  const pass = options.pass === undefined ? undefined : Number(options.pass);
  if (pass !== undefined && !(Number.isSafeInteger(pass) && pass >= 1 && pass <= manifest.passes)) throw new HarnessError(`--pass must be 1 to ${manifest.passes}`);
  const jobs = options.jobs === undefined ? manifest.jobs : Number(options.jobs);
  if (!(Number.isSafeInteger(jobs) && jobs >= 1)) throw new HarnessError('--jobs takes a positive integer');
  const tasks = plan(manifest, { pass, only: options.only && new Set(options.only.split(',')), arms: options.arms && new Set(options.arms.split(',')) });
  if (!tasks.length) throw new HarnessError('the selection matches no run');
  const host = manifest.host;
  const { ghReal, token, versions, profiles } = preflight(manifest, tasks, host);
  console.log(`preflight ok: ${JSON.stringify(versions)}`);
  // A debug pin's run is still made: its tokens and answers stand; only its timing is marked.
  const note = timingNote(profiles);
  if (note) console.log(note);
  if (options['dry-run']) {
    for (const task of tasks) console.log(`pass ${task.pass} ${task.name}`);
    console.log(`${tasks.length} runs, ${jobs} at a time; no session started`);
    return 0;
  }
  return (await runAll(manifest, tasks, { host, token, ghReal, jobs, profiles })) ? 1 : 0;
}

/** Runs `tasks` in order, `jobs` at a time; returns how many produced no result. */
export async function runAll(manifest, tasks, { host, token, ghReal, jobs, profiles = {}, log = console.log }) {
  const ghBin = wrapperBin(manifest);
  let failed = 0;
  const recordLine = ({ task, status, ok }) => {
    if (!ok) failed += 1;
    const line = `pass ${task.pass} ${task.name} ${status}`;
    log(line);
    fs.appendFileSync(path.join(passPath(manifest, task.pass), 'run.log'), `${line}\n`);
  };
  try {
    if (manifest.sessionMode === 'persistent') {
      // One persistent agent session per (pass, arm): keeps MCP server and prompt cache warm task by task via --resume.
      const buckets = new Map();
      for (const task of tasks) {
        const key = `${task.pass}:${task.arm}`;
        if (!buckets.has(key)) buckets.set(key, []);
        buckets.get(key).push(task);
      }
      await pool([...buckets.values()], jobs, async armTasks => {
        const { pass, arm } = armTasks[0];
        const sharedScratch = path.join(manifest.scratch, `pass-${pass}`, `persistent-${arm}`);
        removeTree(sharedScratch);
        let sessionId;
        let lastMarks;
        try {
          if (manifest.warmup && armTasks.some(t => !fs.existsSync(path.join(runPath(manifest, t.pass, t.set, t.id, t.arm), 'result.json')))) {
            const warmTask = { pass, set: 'warmup', id: arm, arm, name: `warmup-${arm}`, prompt: WARMUP_PROMPT };
            const w = await runOne(manifest, warmTask, { host, token, ghReal, ghBin, profiles }, { out: path.join(passPath(manifest, pass), 'warmup', arm), resume: false, persistent: true, sharedScratch, cleanup: false });
            sessionId = w.sessionId;
            lastMarks = w.marks;
            const line = `pass ${pass} warmup ${arm} ${w.status}`;
            log(line);
            fs.appendFileSync(path.join(passPath(manifest, pass), 'run.log'), `${line}\n`);
          }
          for (const task of armTasks) {
            const res = await runOne(manifest, task, { host, token, ghReal, ghBin, profiles }, { persistent: true, sharedScratch, resumeSessionId: sessionId, cleanup: false });
            if (res.sessionId) sessionId = res.sessionId;
            if (res.marks) lastMarks = res.marks;
            recordLine(res);
          }
        } finally {
          if (lastMarks) await stopSessionProcesses(lastMarks);
          removeTreeAndEmptyParents(sharedScratch, manifest.scratch);
        }
      });
    } else {
      if (manifest.warmup) await warmUp(manifest, tasks, { host, token, ghReal, ghBin, profiles }, log);
      await pool(tasks, jobs, task => runOne(manifest, task, { host, token, ghReal, ghBin, profiles }), recordLine);
    }
  } finally {
    removeTreeAndEmptyParents(ghBin, manifest.scratch);
  }
  return failed;
}

/**
 * One untimed session per arm that still has runs, before them: it sends the arm's tools and system prompt once, so
 * the first runs read them from the prompt cache like every later run does, instead of each writing them at once.
 * Stored under <pass dir>/warmup/<arm>/, which no analysis reads.
 */
async function warmUp(manifest, tasks, context, log) {
  const pending = tasks.filter(task => !fs.existsSync(path.join(runPath(manifest, task.pass, task.set, task.id, task.arm), 'result.json')));
  if (!pending.length) return;
  const { pass } = pending[0];
  const arms = [...new Set(pending.map(task => task.arm))];
  await Promise.all(arms.map(async arm => {
    const task = { pass, set: 'warmup', id: arm, arm, name: `warmup-${arm}`, prompt: WARMUP_PROMPT };
    const { status } = await runOne(manifest, task, context, { out: path.join(passPath(manifest, pass), 'warmup', arm), resume: false });
    const line = `pass ${pass} warmup ${arm} ${status}`;
    log(line);
    fs.appendFileSync(path.join(passPath(manifest, pass), 'run.log'), `${line}\n`);
  }));
}

if (isMain(import.meta.url)) await cli(main, HELP);
