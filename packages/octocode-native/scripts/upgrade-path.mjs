#!/usr/bin/env node
// Upgrade-path check for one release line: installs the published launcher
// (`--from`, a spec kept as given), uses it and writes state, upgrades to the local tarballs in
// `--packages`, checks the new package (the MCP server and the CLI) reads that
// state, rolls back, and covers global, npx and skipped-optional-dependency
// installs. Every install, home, cache, npm prefix and temp dir lives under one
// temporary root outside any package tree (the temp dir in /tmp when the root is
// too long for a warm-server socket path).
//
//   node packages/octocode-native/scripts/upgrade-path.mjs --packages <dir> \
//     [--from octocode-mcp@19.1.0 | --from @octocodeai/octocode-mcp@20.3.2] --json <out.json> [--keep]
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import {
  binPath, callText, findTarballs, graphResultIds, graphVerdict, isolatedEnv, killTree, listDaemons, listFiles,
  LAUNCHER_BIN, LAUNCHERS, McpSession, moduleAncestor, packageDir, parseArgs, readJson, run, sameVersion, shim, socketFits, USAGE,
} from './upgrade-path-lib.mjs';
import { pathChecks } from './upgrade-path-steps.mjs';

const require = createRequire(import.meta.url);
const { executableName, getPlatformSuffix, platformPackageName } = require('../bin/platform.cjs');

const DUMMY_TOKEN = 'ghp_upgradePathDummyToken000000000000000';
const NPM = shim('npm');
const NPX = shim('npx');

let options;
try {
  options = parseArgs(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exit(2);
}
if (options.help) {
  console.log(USAGE);
  process.exit(0);
}

const suffix = getPlatformSuffix();
if (!suffix) {
  console.error(`upgrade-path: unsupported host ${process.platform}-${process.arch}`);
  process.exit(2);
}
const packagesDir = resolve(options.packages);
let tarballs;
try {
  tarballs = findTarballs(readdirSync(packagesDir), suffix);
} catch (error) {
  console.error(`upgrade-path: ${packagesDir}: ${error.message}`);
  process.exit(2);
}
const tgz = name => join(packagesDir, tarballs[name]);

// Every install resolves packages it lacks from node_modules above it: under a package tree (this
// repository's .octocode/tmp included) the run would use the workspace's packages, not the release's.
const above = moduleAncestor(realpathSync(tmpdir()));
if (above) {
  console.error(`upgrade-path: the temp dir ${tmpdir()} is under ${join(above, 'node_modules')}, which every install of the run would ` +
    'resolve missing packages from; set TMPDIR to a directory outside any package tree');
  process.exit(2);
}

// One root in the temp dir holds every install, home, cache and npm prefix. The steps' temp dir holds
// the warm-server sockets (<tmp>/octocode-<uid>/serve-<16 hex>.sock), which must fit sockaddr_un: under
// a temp dir too long for that it is a short directory of its own in /tmp, since the server would
// otherwise put its sockets in the user's real /tmp/octocode-<uid>.
const root = mkdtempSync(join(tmpdir(), 'ocu'));
const POSIX = process.platform !== 'win32';
const stepTmp = POSIX && !socketFits(join(root, 't'), process.getuid()) ? mkdtempSync('/tmp/ocu') : join(root, 't');
const dirs = {
  home: join(root, 'home'),
  tmp: stepTmp,
  npmCache: join(root, 'npm-cache'),
  globalPrefix: join(root, 'global'),
};
for (const dir of Object.values(dirs)) mkdirSync(dir, { recursive: true });
// The home in its resolved form (macOS /var → /private/var): older servers allow
// only paths under the home and compare them resolved. The temp dir stays short.
dirs.home = realpathSync(dirs.home);
const env = isolatedEnv(process.env, dirs);
const workspace = join(dirs.home, 'ws');
mkdirSync(join(workspace, 'src'), { recursive: true });
writeFileSync(join(workspace, 'src', 'util.ts'), 'export function helper(x: number) {\n  return x + 1;\n}\n');
writeFileSync(join(workspace, 'src', 'main.ts'), "import { helper } from './util';\n\nexport function main() {\n  return helper(2);\n}\n");

const report = {
  schema: 1,
  startedAt: new Date().toISOString(),
  host: { platform: process.platform, arch: process.arch, suffix, node: process.version },
  packages: packagesDir,
  to: { name: tarballs.launcher, version: tarballs.version, tarballs },
  from: null,
  root,
  tmp: dirs.tmp,
  steps: [],
};
const sessions = new Set();
const children = new Set();
let current = null;

/** Run a command inside the current step and record it. */
function exec(command, args, extra = {}) {
  const result = run(command, args, { cwd: root, timeoutMs: 120_000, ...extra, env: { ...env, ...extra.env } });
  current?.commands.push({
    command: result.command,
    cwd: result.cwd,
    status: result.status,
    signal: result.signal,
    timedOut: result.timedOut,
    error: result.error,
    ms: result.ms,
    stdout: result.stdout.slice(0, 2000),
    stderr: result.stderr.slice(0, 2000),
  });
  return result;
}

const npm = (args, cwd, extra = {}) => exec(NPM, [...args, '--no-audit', '--no-fund'], { cwd, timeoutMs: 600_000, ...extra });

/** One recorded step: `body` returns `{ ok, note?, skip? }` or throws. */
async function step(id, title, body, { required = true } = {}) {
  current = { id, title, required, status: 'FAIL', note: '', ms: 0, commands: [] };
  const started = Date.now();
  try {
    const outcome = (await body()) ?? { ok: true };
    current.note = outcome.note ?? '';
    current.status = outcome.skip ? 'SKIP' : outcome.ok ? 'PASS' : required ? 'FAIL' : 'WARN';
    if (outcome.data) current.data = outcome.data;
  } catch (error) {
    current.note = `threw: ${error.stack ?? error}`;
    current.status = required ? 'FAIL' : 'WARN';
  }
  current.ms = Date.now() - started;
  report.steps.push(current);
  console.log(`${current.status.padEnd(4)} ${id} — ${title}${current.note ? `\n       ${current.note.split('\n').join('\n       ')}` : ''}`);
  const finished = current;
  current = null;
  return finished;
}

function newProject(name) {
  const dir = join(root, 'projects', name);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'package.json'), `${JSON.stringify({ name: `upgrade-path-${name}`, version: '1.0.0', private: true }, null, 2)}\n`);
  return dir;
}

/**
 * Start an MCP session from an installed launcher as a client does: its
 * command bare, through the shim npm wrote (the bin may be the native binary).
 */
function startMcp(installDir, kind, extraEnv = {}) {
  return mcpCommand(binPath(installDir, LAUNCHER_BIN, kind), [], extraEnv);
}

/**
 * An MCP client session; a dummy GitHub token keeps every credential lookup off the OS store. Local tools are on, as
 * `install --enable-local true` writes them (v20 lists them only on request); a step's `extraEnv` can still override.
 */
function mcpCommand(command, args, extraEnv = {}) {
  const session = new McpSession(command, args, {
    cwd: workspace,
    env: { ...env, GITHUB_TOKEN: DUMMY_TOKEN, OCTOCODE_ENABLE_LOCAL: 'true', ...extraEnv },
  });
  sessions.add(session);
  return session;
}

/** A local tool call that works on every contract era: the first argument shape the server accepts. */
async function mcpLocalSearch(session) {
  const shapes = [
    { rgCommand: `rg helper '${workspace}'` },
    { path: workspace, matchString: ['helper'] },
    { path: workspace, matchString: 'helper' },
    { path: workspace, operation: 'text', searchText: 'helper' },
  ].map(query => ({ queries: [query] }));
  let reply;
  for (const args of shapes) {
    reply = await session.request('tools/call', { name: 'localSearch', arguments: args }, 90_000);
    if (reply.result && !reply.result.isError && callText(reply).includes('util.ts')) return { ok: true, reply, args };
  }
  return { ok: false, reply };
}

/** initialize → tools/list → tools/call localSearch on one session, recorded in the current step. */
async function mcpCheck(session, expectVersion) {
  const init = await session.initialize();
  const list = init.result ? await session.request('tools/list', {}) : init;
  const names = (list.result?.tools ?? []).map(tool => tool.name);
  const call = names.includes('localSearch') ? await mcpLocalSearch(session) : { ok: false };
  current.commands.push(mcpRecord(session, init, names, call));
  const server = init.result?.serverInfo ?? {};
  const versionOk = !expectVersion || sameVersion(server.version ?? '', expectVersion);
  const expected = versionOk ? '' : `; expected version ${expectVersion}`;
  return {
    ok: Boolean(init.result) && call.ok && versionOk,
    note: `serverInfo ${server.name ?? '?'} ${server.version ?? '?'}; ${names.length} tools; localSearch ${call.ok ? 'ok' : 'failed'}${expected}`,
    names,
  };
}

function mcpRecord(session, init, names, call) {
  const initError = init.error ?? init.closed ?? (init.timedOut ? 'timeout' : undefined);
  return {
    command: `${session.command} (stdio MCP: initialize, tools/list, tools/call localSearch)`,
    serverInfo: init.result?.serverInfo ?? null,
    initError,
    tools: names,
    call: callText(call.reply).slice(0, 600),
    callError: call.reply?.error ?? call.reply?.closed,
    stderr: session.stderr.slice(0, 1500),
  };
}

/** Write a query file and run `<bin> <tool> --input <file>` (no JSON on the command line: cmd.exe quoting). */
function toolCall(bin, tool, query, cwd = workspace) {
  const file = join(root, `query-${Date.now()}-${Math.random().toString(16).slice(2)}.json`);
  writeFileSync(file, JSON.stringify(query));
  return exec(bin, [tool, '--input', file], { cwd });
}

/** `localSearch` across contract eras: one rgCommand (current), matchString as an array (20.2+) or a string (older). */
function cliLocalSearch(bin) {
  let result;
  for (const query of [{ rgCommand: `rg helper '${workspace}'` }, { path: workspace, matchString: ['helper'] }, { path: workspace, matchString: 'helper' }]) {
    result = toolCall(bin, 'localSearch', { queries: [query] });
    if (result.status === 0 && result.stdout.includes('util.ts')) return { ok: true, result };
  }
  return { ok: false, result };
}

/** An npm registry read that fills the home response cache, across contract eras. */
function artifactSearch(bin) {
  let result;
  for (const query of [{ operation: 'resolve', ecosystem: 'npm', packageName: 'semver' }, { ecosystem: 'npm', packageName: 'semver' }]) {
    result = toolCall(bin, 'artifactSearch', { queries: [query] });
    if (result.status === 0) return result;
  }
  return result;
}

// The graph tools through their generated CLI commands, scoped to the workspace root: behind the graph
// distribution's `__graph` selector (what `octocode-graph` runs), or top-level on a binary from before it.
function graphTool(bin, name, input) {
  const selector = exec(bin, ['__graph', 'schema', name]).status === 0 ? ['__graph'] : [];
  return exec(bin, [...selector, name, '--json', JSON.stringify(input)], { cwd: workspace });
}

/** Whether `bin` serves the graph tools, behind `__graph` or top-level. */
function hasGraph(bin) {
  return exec(bin, ['__graph', 'schema', 'graphBuild']).status === 0 || exec(bin, ['schema', 'graphBuild']).status === 0;
}

function graphBuild(bin) {
  return graphTool(bin, 'graphBuild', { queries: [{ path: '.' }] });
}

function graphCallers(bin) {
  return graphTool(bin, 'graphQuery', { queries: [{ operation: 'callers', path: '.', target: 'src/util.ts#helper' }] });
}

function startOldDaemon(binary) {
  const socketDir = join(dirs.tmp, `octocode-${process.getuid()}`);
  mkdirSync(socketDir, { recursive: true, mode: 0o700 });
  const socket = join(socketDir, 'serve-0123456789abcdef.sock');
  const child = spawn(binary, ['serve', '--socket', socket], { cwd: workspace, env, stdio: 'ignore' });
  const exit = new Promise(resolveExit => child.once('exit', (code, signal) => resolveExit({ code, signal })));
  children.add(child);
  return { child, socket, exit };
}

/**
 * The installed platform binary, hoisted or nested under the package that
 * depends on it: the one file besides its README the installed manifest ships,
 * so a published release is read as it was packed.
 */
function nativeBinary(dir, kind) {
  const name = platformPackageName(suffix);
  const candidates = [
    packageDir(dir, name, kind),
    ...[...LAUNCHERS, '@octocodeai/octocode-native'].map(parent => join(packageDir(dir, parent, kind), 'node_modules', name)),
  ];
  const installed = candidates.find(candidate => existsSync(join(candidate, 'package.json')));
  if (!installed) return join(candidates[0], executableName());
  const file = readJson(join(installed, 'package.json')).files?.find(entry => entry !== 'README.md') ?? executableName();
  return join(installed, file);
}

/** The `--from` spec as given; without one, npm's `latest` of the launcher the release ships. */
async function resolveFrom() {
  if (options.from) {
    report.from = options.from;
    return;
  }
  const name = tarballs.launcher;
  const view = run(NPM, ['view', name, 'dist-tags.latest'], { cwd: root, env, timeoutMs: 60_000 });
  if (view.status !== 0 || !view.stdout.trim()) throw new Error(`npm view ${name} dist-tags.latest failed: ${view.stderr}`);
  const version = view.stdout.trim();
  report.from = { name, version, spec: `${name}@${version}` };
}

async function cleanup() {
  for (const session of sessions) await session.close(3_000);
  for (const child of children) killTree(child.pid);
  for (const daemon of listDaemons(dirs.tmp)) killTree(daemon.pid);
  if (!options.keep) {
    for (const dir of new Set([root, dirs.tmp])) {
      try {
        rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
      } catch (error) {
        console.error(`upgrade-path: could not remove ${dir}: ${error.message}`);
      }
    }
  }
}

const context = {
  DUMMY_TOKEN, NPX, artifactSearch, cliLocalSearch, dirs, env, exec, graphBuild, graphCallers, graphResultIds, graphVerdict, hasGraph, listDaemons,
  listFiles, mcpCheck, mcpCommand, mcpLocalSearch, nativeBinary, newProject, npm, report, root,
  startMcp, startOldDaemon, step, tarballs, tgz, workspace, suffix,
  get current() { return current; },
};

let exitCode = 0;
try {
  await resolveFrom();
  console.log(`upgrade-path: ${report.from.spec} → ${tarballs.launcher}@${tarballs.version} on ${suffix}; root ${root}; temp ${dirs.tmp}`);
  await pathChecks(context);
} catch (error) {
  report.fatal = String(error.stack ?? error);
  console.error(`upgrade-path: ${report.fatal}`);
  exitCode = 1;
} finally {
  await cleanup();
}
const count = status => report.steps.filter(entry => entry.status === status).length;
report.summary = { pass: count('PASS'), fail: count('FAIL'), warn: count('WARN'), skip: count('SKIP') };
report.finishedAt = new Date().toISOString();
mkdirSync(dirname(resolve(options.json)), { recursive: true });
writeFileSync(resolve(options.json), `${JSON.stringify(report, null, 2)}\n`);
console.log(`upgrade-path: ${report.summary.pass} pass, ${report.summary.fail} fail, ${report.summary.warn} warn, ${report.summary.skip} skip → ${resolve(options.json)}`);
process.exit(exitCode || (report.summary.fail ? 1 : 0));
