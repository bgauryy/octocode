// One isolated host per invocation. A session keeps its thread across questions.
import { createHash } from 'node:crypto';
import { spawn, execFileSync } from 'node:child_process';
import {
  globSync,
  constants,
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  writeFileSync,
  symlinkSync,
  rmSync,
  realpathSync,
  existsSync,
  createWriteStream,
} from 'node:fs';
import { homedir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { discoverySizes, requestUsage } from './requests.mjs';
import { measure, splitUsage } from './metrics.mjs';
import { measure as overlap } from './overlap.mjs';
import { runOctocodeRpc } from './octocode.mjs';
import { runSession } from './session.mjs';
import { timing } from './timing.mjs';
import { drainServer } from './workers.mjs';

process.umask(0o077);
const [round, model, role, id, ...answers] = process.argv.slice(2);
const session = id === '--session';
const judge = role === 'judge';
const externalPair = judge && answers.length === 4;
const octo = Boolean(model?.includes('/'));
const carbon = !octo && model?.startsWith('gemini-');
const validModel = octo
  ? /^[\w.-]+\/[\w.-]+(?::[\w-]+)?$/.test(model)
  : Boolean(model && /^[\w-][\w.-]*$/.test(model));
if (
  !round ||
  !validModel ||
  !(id && /^[\w-][\w.-]*$/.test(id)) ||
  !['gh', 'v19', 'v20', 'judge'].includes(role) ||
  (session
    ? judge || carbon || !answers.length
    : !externalPair && answers.length !== (judge ? 2 : 0)) ||
  (judge && carbon)
)
  throw Error(
    'Usage: node scripts/agent.mjs ROUND MODEL gh|v19|v20|judge QUESTION_ID [ANSWER_X ANSWER_Y [QUESTION_FILE CHECKS_FILE]] or gh|v19|v20 --session QUESTION_FILES...'
  );
const base = resolve(import.meta.dirname, '..');
const read = file => readFileSync(file, 'utf8');
const instruction = name => read(join(base, 'instructions', `${name}.md`));
const questions = session
  ? answers.map(file => ({ id: basename(file, '.md'), text: read(file) }))
  : [];
if (
  questions.some(
    q => !/^[A-Za-z0-9_-]+$/.test(q.id) || !q.text.trim() || q.id === 'metrics'
  ) ||
  new Set(questions.map(q => q.id)).size !== questions.length
)
  throw Error('Provide nonempty questions with distinct file names');
const question = session
  ? ''
  : read(
      externalPair ? answers[2] : join(base, 'questions', `${id}.md`)
    ).trim();
const location = `questions/${id}.md`;
const tool = role === 'gh' ? 'gh CLI' : 'Octocode MCP';
const source = role === 'v19' || role === 'v20';
const root = realpathSync(round);
const modelDir = octo
  ? model.replaceAll('/', '__').replaceAll(':', '-')
  : model;
const lane = join(root, modelDir, role),
  out = join(lane, session ? 'session' : id),
  cache = join(lane, 'cache');
const system = judge
  ? instruction('judge')
  : instruction('system') + instruction(source ? 'mcp' : 'cli');
const vars = { id, location, question, answer: 'answer.md', tools: tool };
function assignment() {
  if (!judge)
    return instruction('question').replace(/{{(\w+)}}/g, (_, key) => vars[key]);
  const section = externalPair
    ? read(answers[3]).trim()
    : read(join(base, 'answers.md'))
        .split(/^## /m)
        .find(s => s.split('\n')[0].trim() === id);
  if (!section) throw Error('Missing source checks');
  const [x, y] = answers.slice(0, 2).map(read);
  if (
    !x.trim() ||
    !y.trim() ||
    realpathSync(answers[0]) === realpathSync(answers[1])
  )
    throw Error('Two distinct, complete answers are required');
  return JSON.stringify({ question, sourceChecks: section, X: x, Y: y });
}
const prompt = session ? null : assignment();
if (session) {
  mkdirSync(join(root, modelDir), { recursive: true });
  mkdirSync(lane); // A session owns its cache, including on failed attempts.
} else if (existsSync(join(lane, 'session')))
  throw Error('Use a separate round for individual answers');
mkdirSync(cache, { recursive: true });
let server, nativeSha256;
if (source) {
  let command =
    role === 'v19'
      ? join(root, 'v19/node_modules/.bin/octocode-mcp')
      : JSON.parse(read(join(root, 'build.json'))).path;
  if (
    role === 'v19' &&
    JSON.parse(read(join(root, 'v19/node_modules/octocode-mcp/package.json')))
      .version !== '19.1.0'
  )
    throw Error('Expected octocode-mcp@19.1.0');
  if (!existsSync(command)) throw Error('Missing pinned MCP server');
  if (role === 'v20') {
    const local = join(cache, 'octocode-mcp');
    // Keep the pinned bytes, but give each lane a private Unix worker identity.
    if (!existsSync(local))
      copyFileSync(
        command,
        local,
        constants.COPYFILE_FICLONE | constants.COPYFILE_EXCL
      );
    const sha = createHash('sha256').update(readFileSync(local)).digest('hex');
    if (sha !== JSON.parse(read(join(root, 'build.json'))).sha256)
      throw Error('Changed MCP binary');
    nativeSha256 = sha;
    command = local;
  }
  server = { command, args: [], env: { HOME: cache, TMPDIR: cache } };
}
mkdirSync(out); // Never overwrite a previous answer or a failed attempt.

const save = (name, text) =>
  writeFileSync(join(out, name), text, { flag: 'wx' });
const { PATH, USER } = process.env;
const token = judge
  ? ''
  : execFileSync('gh', ['auth', 'token', '--hostname', 'github.com'], {
      encoding: 'utf8',
    }).trim();
const profile = { id, model, role, completed: false };
if (nativeSha256) profile.nativeSha256 = nativeSha256;
if (role === 'v19') profile.packageVersion = '19.1.0';
if (role === 'gh' && session) {
  const version = execFileSync('gh', ['--version'], { encoding: 'utf8' });
  profile.ghVersion = /^gh version ([\d.]+)/.exec(version)?.[1] ?? null;
}
if (session)
  profile.questionsSha256 = createHash('sha256')
    .update(JSON.stringify(questions))
    .digest('hex');
let workspace, log, stderr, child, start, failure, cleanupFailure;
/** @type {Promise<number> | undefined} */
let done;
const elapsed = () => Math.round(performance.now() - start);
const job = mkdtempSync(join(out, 'private-'));
try {
  await run();
} catch (err) {
  failure = err;
} finally {
  if (child?.pid && child.exitCode === null && child.signalCode === null) {
    child.stdin?.destroy();
    child.kill();
  }
  if (done !== undefined) {
    const killTimer = setTimeout(() => {
      if (child?.exitCode === null && child?.signalCode === null)
        child.kill('SIGKILL');
    }, 5_000);
    killTimer.unref();
    profile.exit ??= await done;
    clearTimeout(killTimer);
  }
  if (start !== undefined) profile.wallMs ??= elapsed();
  log?.end();
  stderr?.end();
  save('metrics.json', JSON.stringify(profile, null, 2));
  try {
    if (session && role === 'v20' && server?.command)
      await drainServer(server.command);
    if (workspace)
      rmSync(workspace, {
        recursive: true,
        force: true,
        maxRetries: 3,
        retryDelay: 50,
      });
    rmSync(job, {
      recursive: true,
      force: true,
      maxRetries: 3,
      retryDelay: 50,
    });
  } catch (cleanupError) {
    cleanupFailure = cleanupError;
  }
}
if (failure && cleanupFailure) {
  const msg = failure instanceof Error ? failure.message : 'Agent run failed';
  throw new AggregateError([failure, cleanupFailure], msg, { cause: failure });
}
if (failure) throw failure;
if (cleanupFailure) throw cleanupFailure;

async function run() {
  const env = {
    PATH,
    USER,
    HOME: job,
    TMPDIR: job,
    OCTOCODE_LANE: 'github-bench',
    GITHUB_TOKEN: token,
  };
  if (role === 'gh')
    Object.assign(env, {
      GH_PROMPT_DISABLED: '1',
      GH_NO_UPDATE_NOTIFIER: '1',
      GH_CONFIG_DIR: join(cache, 'config'),
      GH_CACHE_DIR: join(cache, 'gh'),
      npm_config_cache: join(cache, 'npm'),
      npm_config_update_notifier: 'false',
      XDG_CACHE_HOME: join(cache, 'xdg'),
    });
  let cwd = '/var/empty';
  const trace = timing();
  let args,
    stdin = prompt;
  if (carbon) {
    // AGY uses the host login. Only the disposable workspace receives MCP config.
    env.HOME = homedir();
    if (role === 'gh') {
      env.SHELL = '/bin/bash';
      env.GH_PAGER = 'cat';
      env.NO_COLOR = '1';
    }
    const parent = join(homedir(), '.octocode/tmp');
    mkdirSync(parent, { recursive: true });
    // The daemon keys its cache by workspace. Recreate an empty directory
    // at the same private path without persisting workspace files or history.
    const key = createHash('sha256').update(lane).digest('hex');
    cwd = join(parent, `octocode-agent-${key}`);
    mkdirSync(cwd);
    workspace = cwd;
    const settings = {
      trustedWorkspaces: [cwd],
      // Auto mode tries the network-restricted sandbox first even for
      // allowed commands. Use the host's permission checks on the first call.
      ...(role === 'gh'
        ? { agentMode: '', toolPermission: 'request-review' }
        : {}),
      permissions: {
        deny: [
          `read_file(${join(homedir(), '.gemini/skills')})`,
          `read_file(${join(homedir(), '.agents/skills')})`,
          `read_file(${base})`,
          source ? 'command(*)' : 'mcp(*)',
        ],
        allow: source
          ? ['mcp(source:*)']
          : [
              // POSIX command rules are literal token prefixes. A trailing
              // space and star would require a literal star argument.
              `write_file(${cache})`,
              ...[
                'api',
                'search',
                'repo list',
                'repo view',
                'help',
                'version',
                'pr view',
                'pr list',
                'pr diff',
                'pr checks',
                'pr status',
                'issue status',
                'issue list',
                'issue view',
                'release list',
                'release view',
                'run list',
                'run view',
                'workflow list',
                'workflow view',
              ].map(op => `command(gh ${op})`),
              'command(npm view)',
              'command(echo)',
              'command(printf)',
              'command(jq)',
              'command(sort)',
              'command(uniq)',
              'command(tr)',
              'command(rg)',
              'command(grep)',
              'command(head)',
              'command(sed)',
              'command(awk)',
              'command(tail)',
              'command(nl)',
              'command(cut)',
              'command(wc)',
              'command(base64 -D)',
              'command(base64 -d)',
              'command(base64 --decode)',
            ],
      },
    };
    if (source) {
      mkdirSync(join(cwd, '.agents'));
      writeFileSync(
        join(cwd, '.agents/mcp_config.json'),
        JSON.stringify({ mcpServers: { source: server } })
      );
    }
    args = [
      '--no-server',
      '--disable-slash-commands',
      '--log-file',
      join(job, 'agy.log'),
      '--model',
      model,
      '--settings',
      JSON.stringify(settings),
      '--output-format',
      'stream-json',
      '--print',
      `${system}\n${prompt}`,
    ];
    stdin = '';
  } else if (octo) {
    const parent = join(homedir(), '.octocode/tmp');
    mkdirSync(parent, { recursive: true });
    workspace = mkdtempSync(join(parent, 'octocode-bench-'));
    const agentDir = join(workspace, 'agent');
    cwd = join(workspace, 'work');
    mkdirSync(agentDir);
    mkdirSync(cwd);
    const hostAgentDir =
      process.env.OCTOCODE_CODING_AGENT_DIR ??
      join(homedir(), '.octocode/octocodecode');
    for (const cfg of ['auth.json', 'models.json']) {
      const target = join(hostAgentDir, cfg);
      if (existsSync(target)) symlinkSync(target, join(agentDir, cfg));
    }
    env.OCTOCODE_MCP = '0';
    env.OCTOCODE_CODING_AGENT_DIR = agentDir;
    if (role === 'gh') {
      env.GH_PAGER = 'cat';
      env.NO_COLOR = '1';
      env.ZDOTDIR = job;
      writeFileSync(
        join(job, '.zshenv'),
        'unsetopt BG_NICE\nTMPPREFIX="$TMPDIR/zsh"\n'
      );
    }
    if (source) {
      writeFileSync(
        join(agentDir, 'mcp.json'),
        JSON.stringify({
          mcpServers: {
            source: {
              command: server.command,
              args: server.args,
              env: {
                HOME: cache,
                TMPDIR: cache,
                GITHUB_TOKEN: token,
                OCTOCODE_LANE: 'github-bench',
              },
              exposure: 'direct',
            },
          },
        })
      );
    }
    const octoSystem = session
      ? `${system.trimEnd()}\n${instruction('session').trim().replace('{{count}}', String(questions.length))}`
      : system;
    const toolFlags =
      role === 'gh'
        ? ['--no-mcp', '--tools', 'bash']
        : source
          ? [
              '--no-builtin-tools',
              '--tools',
              role === 'v19'
                ? 'mcp__source__ghSearch,mcp__source__ghGetFileContent,mcp__source__ghSearchHistory,mcp__source__ghGetHistoryItem,mcp__source__npmSearch'
                : 'mcp__source__*',
            ]
          : ['--no-mcp', '--no-tools'];
    args = [
      '--mode',
      'rpc',
      '--no-dialogs',
      '--no-session',
      '--no-skills',
      '--no-prompt-templates',
      '--no-themes',
      '--no-context-files',
      '--offline',
      '--trust',
      '--permission-mode',
      'full',
      '--model',
      model,
      '--system-prompt',
      octoSystem,
      ...toolFlags,
    ];
    stdin = '';
  } else {
    if (role === 'gh') {
      // zsh normally calls nice(5) for background pipelines, which
      // macOS denies in Codex's sandbox. Keep the inherited priority.
      env.ZDOTDIR = job;
      // zsh here-strings use TMPPREFIX, which otherwise points into
      // /tmp even though this process has its own private TMPDIR.
      writeFileSync(
        join(job, '.zshenv'),
        'unsetopt BG_NICE\nTMPPREFIX="$TMPDIR/zsh"\n'
      );
    }
    // Codex refuses to create its PATH helpers beneath TMPDIR.
    env.TMPDIR = mkdtempSync(join(job, 'tmp-'));
    env.CODEX_HOME = join(job, 'codex');
    mkdirSync(env.CODEX_HOME);
    symlinkSync(
      join(process.env.CODEX_HOME ?? join(homedir(), '.codex'), 'auth.json'),
      join(env.CODEX_HOME, 'auth.json')
    );
    const file = join(job, 'instructions.md');
    writeFileSync(file, system);
    const access =
      role === 'gh'
        ? [
            '-c',
            'sandbox_workspace_write.network_access=true',
            '-c',
            'sandbox_workspace_write.exclude_slash_tmp=true',
            '-c',
            'shell_environment_policy.inherit=all',
          ]
        : ['--disable', 'shell_tool'];
    const enabled =
      role === 'v19'
        ? ',enabled_tools=["ghSearch","ghGetFileContent","ghSearchHistory","ghGetHistoryItem","npmSearch"]'
        : '';
    const config = source
      ? `mcp_servers.source={command=${JSON.stringify(server.command)},args=[],env_vars=["GITHUB_TOKEN","OCTOCODE_LANE"],env={HOME=${JSON.stringify(cache)},TMPDIR=${JSON.stringify(cache)}},required=true${enabled}}`
      : 'mcp_servers={}';
    const shared = [
      ...access,
      ...[
        'apps',
        'plugins',
        'multi_agent',
        'mcp_connection_sharing',
        'shell_snapshot',
      ].flatMap(k => ['--disable', k]),
      '-c',
      'approval_policy=never',
      '-c',
      'web_search=disabled',
      '-c',
      'model_reasoning_effort=low',
      '-c',
      config,
    ];
    args = session
      ? [
          'app-server',
          '--stdio',
          ...shared,
          ...(source
            ? []
            : [
                '-c',
                `sandbox_workspace_write.writable_roots=[${JSON.stringify(cache)}]`,
              ]),
        ]
      : [
          'exec',
          '--skip-git-repo-check',
          '--ignore-rules',
          '--ignore-user-config',
          ...(role === 'gh'
            ? ['-s', 'workspace-write', '--add-dir', cache]
            : ['-s', 'read-only']),
          ...shared,
          '-c',
          `model_instructions_file=${JSON.stringify(file)}`,
          '-m',
          model,
          '--json',
          '-',
        ];
  }
  start = performance.now();
  log = createWriteStream(join(out, 'events.jsonl'), { flags: 'wx' });
  stderr = createWriteStream(join(out, 'stderr'), { flags: 'wx' });
  child = spawn(octo ? 'octocode' : carbon ? 'agy' : 'codex', args, {
    env,
    cwd,
    stdio: 'pipe',
  });
  done = new Promise(ok => {
    child.once('error', error => {
      profile.spawnError = error.code;
      ok(1);
    });
    child.once('close', n => ok(n ?? 1));
  });
  child.stderr.pipe(stderr);
  child.stdin.on('error', err => {
    profile.stdinError = err.code;
  });
  if (octo) {
    const rpc = await runOctocodeRpc({
      child,
      workspace,
      model,
      role,
      session,
      questions: session ? questions : [{ id, text: prompt }],
      save,
      elapsed,
      log: event =>
        log.write(`${JSON.stringify({ ms: elapsed(), ...event })}\n`),
    });
    profile.agentVersion = rpc.agentVersion;
    profile.exit = await done;
    if (profile.exit) throw Error('Octocode run failed');
    if (session) {
      profile.startupMs = rpc.startupMs;
      profile.turns = rpc.turns;
      profile.completed = true;
      console.log(out);
      return;
    }
    const { row, answer } = rpc.single;
    profile.wallMs = elapsed();
    save('answer.md', answer);
    save('requests.json', JSON.stringify(row.requests));
    profile.usage = {
      input_tokens: row.input,
      cached_input_tokens: row.cached,
      output_tokens: row.output,
    };
    Object.assign(profile, {
      startupMs: rpc.startupMs,
      input: row.input,
      cached: row.cached,
      output: row.output,
      uncached: row.uncached,
      firstFresh: row.firstFresh,
      laterFresh: row.laterFresh,
      actions: row.actions,
      compactions: row.compactions,
    });
    if (row.overlap) profile.overlap = row.overlap;
    profile.completed = true;
    console.log(join(out, 'answer.md'));
    return;
  }
  if (session) {
    const series = await runSession({
      child,
      model,
      role,
      cwd,
      questions,
      save,
      elapsed,
      system: `${system.trimEnd()}\n${instruction('session').trim().replace('{{count}}', String(questions.length))}`,
      log: event =>
        log.write(`${JSON.stringify({ ms: elapsed(), ...event })}\n`),
    });
    Object.assign(profile, series);
    profile.exit = await done;
    if (profile.exit) throw Error('Codex session failed');
    profile.completed = true;
    console.log(out);
    return;
  }
  child.stdin.end(stdin);
  let answer, usage;
  const events = [];
  const steps = [];
  for await (const line of createInterface({ input: child.stdout })) {
    log.write(`${line}\n`);
    const event = JSON.parse(line);
    if (carbon) {
      if (event.init) profile.actualModel = event.init.model;
      if (event.step_update?.state === 'DONE' && event.step_update.usage)
        steps.push(event.step_update.usage);
      if (event.result?.status === 'SUCCESS') {
        answer = event.result.response;
        usage = event.result.usage;
      }
    } else {
      events.push(event);
      trace.record(event, elapsed());
      if (
        event.type === 'item.completed' &&
        event.item.type === 'agent_message'
      )
        answer = event.item.text;
      if (event.type === 'turn.completed') usage = event.usage;
    }
  }
  profile.exit = await done;
  profile.wallMs = elapsed();
  if (profile.exit || !answer?.trim() || !usage)
    throw Error('Incomplete turn. Inspect private trace.');
  save('answer.md', answer);
  profile.usage = usage;
  if (carbon) {
    if (profile.actualModel !== model) throw Error('Unexpected AGY model');
    save('requests.json', JSON.stringify(steps));
    for (const field of [
      'input_tokens',
      'output_tokens',
      'cache_read_tokens',
    ]) {
      if (
        !steps.length ||
        steps.reduce((total, r) => total + r[field], 0) !== usage[field]
      )
        throw Error('Check AGY usage in private trace');
    }
  } else {
    const files = globSync('sessions/**/rollout-*.jsonl', {
      cwd: env.CODEX_HOME,
    });
    if (files.length !== 1) throw Error('Expected a single conversation');
    const rollout = read(join(env.CODEX_HOME, files[0]))
      .trim()
      .split('\n')
      .map(line => JSON.parse(line));
    const requests = requestUsage(rollout, model);
    if (source) profile.discoveryChars = discoverySizes(rollout);
    save('requests.json', JSON.stringify(requests));
    Object.assign(
      profile,
      trace.finish(profile.wallMs),
      splitUsage(
        {
          input: usage.input_tokens,
          cached: usage.cached_input_tokens,
          output: usage.output_tokens,
          uncached: usage.input_tokens - usage.cached_input_tokens,
        },
        requests
      )
    );
    if (judge && profile.durationsMs.length)
      throw Error('Unexpected judge action');
    if (role === 'v20' || role === 'gh') {
      profile.research = measure(events, role);
      if (role === 'v20') profile.overlap = overlap(events);
    }
  }
  profile.completed = true;
  console.log(join(out, 'answer.md'));
}
