// Later upgrade paths for upgrade-path.mjs: settings from the previous
// octocode-mcp era, rollback to the `--from` spec, re-upgrade, and an
// install without the optional platform package.
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  binPath, excerpt, fallbackVerdict, fileIdentity, LAUNCHER_BIN, packageDir, readJson, reportsVersion, sameVersion, shimTarget,
} from './upgrade-path-lib.mjs';

const POSIX = process.platform !== 'win32';
const CALLER = 'src/main.ts#main';

function parseJson(text) {
  try {
    return JSON.parse(String(text).trim());
  } catch {
    return null;
  }
}

/** A running server across an npm change to its install: an answer, or a clean failure, never a hang. */
export async function survives(ctx, session) {
  const call = await ctx.mcpLocalSearch(session);
  const exit = await session.close();
  const reply = call.reply ?? {};
  const clean = call.ok || Boolean(reply.error) || Boolean(reply.closed && !reply.closed.signal);
  return {
    ok: !reply.timedOut && clean,
    note: call.ok ? 'answered localSearch' : `no answer: ${excerpt(JSON.stringify(reply), 300)}; exit ${JSON.stringify(exit)}`,
  };
}

/**
 * The new server under settings the previous octocode-mcp documented. Renamed
 * ones (ENABLE_LOCAL, ENABLE_CLONE, OCTOCODE_TOKEN, .octocoderc
 * local.enableClone) are no longer read: local tools stay listed and cloning
 * stays off. Removed ones (OCTOCODE_OUTPUT_FORMAT, .octocoderc output.format)
 * and renamed tool names in TOOLS_TO_RUN are reported.
 */
export async function legacySettings(ctx, mcp) {
  const home = join(ctx.root, 'legacy-home');
  const octocodeHome = join(home, '.octocode');
  mkdirSync(octocodeHome, { recursive: true });
  writeFileSync(join(octocodeHome, '.octocoderc'), `${JSON.stringify({ local: { enableClone: true }, output: { format: 'json' } })}\n`);
  writeFileSync(join(octocodeHome, '.env'), `OCTOCODE_TOKEN=${ctx.DUMMY_TOKEN}\nENABLE_LOCAL=false\n`);
  const homeEnv = { HOME: home, USERPROFILE: home, OCTOCODE_HOME: octocodeHome };
  const view = parseJson(ctx.exec(ctx.nativeBinary(mcp, 'project'), ['config', '--json'], { env: homeEnv }).stdout);
  const diagnostics = (view?.diagnostics ?? []).map(entry => entry.message).join('\n');
  const removedReported = /output\.format/.test(diagnostics);
  const old = await listTools(ctx, mcp, {
    ...homeEnv, ENABLE_LOCAL: 'false', ENABLE_CLONE: 'true', OCTOCODE_TOKEN: ctx.DUMMY_TOKEN, OCTOCODE_OUTPUT_FORMAT: 'yaml',
  });
  const localListed = old.names.includes('localSearch');
  const cloneHidden = !old.names.includes('ghCloneRepo');
  // Tool names the previous server listed, in the tool-list settings.
  const renamed = await listTools(ctx, mcp, { ...homeEnv, TOOLS_TO_RUN: 'localSearch,localGetFileContent,ghSearch' });
  const renamedReported = /localGetFileContent/.test(renamed.stderr) && /ghSearch\b/.test(renamed.stderr);
  ctx.current.commands[0].diagnostics = diagnostics;
  return {
    ok: removedReported && localListed && cloneHidden && renamedReported,
    note: `.octocoderc output.format ${removedReported ? 'reported' : 'silent'}; ` +
      `ENABLE_LOCAL=false (no longer read) → localSearch ${localListed ? 'listed' : 'hidden'}; ` +
      `ENABLE_CLONE=true (no longer read) → ghCloneRepo ${cloneHidden ? 'not listed' : 'listed'}; ` +
      `TOOLS_TO_RUN=localSearch,localGetFileContent,ghSearch → [${renamed.names.join(',')}], old names ${renamedReported ? 'reported' : 'not reported'}`,
  };
}

/** tools/list of a new server started with `extraEnv`, recorded in the current step. */
async function listTools(ctx, mcp, extraEnv) {
  const session = ctx.startMcp(mcp, 'project', extraEnv);
  const init = await session.initialize();
  const list = init.result ? await session.request('tools/list', {}) : init;
  await session.close();
  const names = (list.result?.tools ?? []).map(tool => tool.name);
  const shown = Object.entries(extraEnv).filter(([name]) => !/HOME|USERPROFILE|TOKEN/.test(name)).map(([name, value]) => `${name}=${value}`);
  ctx.current.commands.push({ command: `${session.command} (tools/list) with ${shown.join(' ')}`, tools: names, stderr: session.stderr.slice(0, 1500) });
  return { names, stderr: session.stderr };
}

/**
 * Back to the `--from` spec as given in the project `dir`: remove what the upgrade added (the platform
 * package, and the release's launcher when it is another package), install the spec, and check that its
 * command is the old package again.
 */
function rollBack(ctx, dir, { from, fromName, fromSpec, toName, renamed, platformName }) {
  const remove = ctx.npm(['uninstall', platformName, ...(renamed ? [toName] : [])], dir);
  const install = ctx.npm(['install', fromSpec], dir);
  const manifest = join(packageDir(dir, fromName, 'project'), 'package.json');
  const installed = existsSync(manifest) ? readJson(manifest).version : null;
  const shim = shimTarget(binPath(dir, LAUNCHER_BIN, 'project'), packageDir(dir, fromName, 'project'), fromName);
  const left = renamed && existsSync(packageDir(dir, toName, 'project'));
  const leftNote = left ? `; ${toName} still installed` : '';
  return {
    ok: remove.status === 0 && install.status === 0 && installed === from && shim.ok && !left,
    note: `uninstall exit ${remove.status}, install exit ${install.status}; installed ${fromName} ${installed ?? 'none'}; ${shim.note}${leftNote}`,
  };
}

export async function rollbackChecks(ctx, run) {
  const { cli, mcp, bin, from, fromSpec, to, toName, renamed, platformName, oldGraph, upgradedBinary, daemonDelta } = run;
  const { step, npm, exec, tgz, dirs } = ctx;
  await step('state.new.write', `${to} writes a setting and a graph for the rollback`, () => {
    const set = exec(bin, ['config', 'set', 'OCTOCODE_REDACT_EMAILS', 'false']);
    const build = ctx.graphBuild(bin);
    return { ok: set.status === 0 && build.status === 0 };
  });
  let running = null;
  if (POSIX) {
    running = ctx.startMcp(mcp, 'project');
    await running.initialize();
  }
  const removed = `npm uninstall ${platformName}${renamed ? ` ${toName}` : ''}; npm install ${fromSpec}`;
  await step('rollback.mcp.install', `${removed} over ${to}${running ? ', new server running' : ''}`, () => rollBack(ctx, mcp, run));
  await step('rollback.mcp.survives', `the running ${toName}@${to} answers after npm replaced its binary, or fails clearly`, () => (
    running ? survives(ctx, running) : { skip: true, note: 'Windows: npm cannot replace files of a running server' }
  ));
  await step('rollback.mcp.session', `${fromSpec} after rollback: initialize, tools/list, tools/call`, async () => {
    const session = ctx.startMcp(mcp, 'project');
    const result = await ctx.mcpCheck(session, from);
    await session.close();
    return result;
  });
  await step('rollback.cli.install', `${removed} over ${to}`, () => rollBack(ctx, cli, run));
  await step('rollback.cli.state', `${fromSpec} reads the state ${to} wrote`, () => {
    // A release without a native binary has no CLI to read it with.
    const old = ctx.nativeBinary(cli, 'project');
    if (!existsSync(old)) return { skip: true, note: `${fromSpec} ships no native CLI` };
    const setting = exec(old, ['config', 'get', 'OCTOCODE_REDACT_EMAILS']);
    const token = exec(old, ['config', 'check', 'GH_TOKEN']);
    const search = ctx.cliLocalSearch(old);
    const query = oldGraph.status === 'PASS' ? ctx.graphCallers(old) : null;
    const graph = query ? ctx.graphVerdict(query, [CALLER]) : null;
    return {
      ok: setting.stdout.trim().endsWith('false') && token.status === 0 && search.ok && (!graph || graph.ok),
      note: `OCTOCODE_REDACT_EMAILS '${setting.stdout.trim()}'; GH_TOKEN check exit ${token.status}; localSearch ${search.ok ? 'ok' : 'failed'}; ` +
        `${to} graph → ${graph ? `${graph.kind} (exit ${query.status}): ${excerpt(query.stderr || query.stdout, 220)}` : 'n/a'}`,
    };
  });
  // The reinstall writes the binary the first upgrade wrote, at the same path, as a new file (inode and
  // mtime): the warm-server key covers the file, so no daemon of the earlier file may answer.
  await step('daemon.reupgrade', `re-upgrade to ${to}: same bytes, same path, new file; earlier ${to} daemons are not reused`, () => {
    const install = npm(['install', tgz('mcp'), tgz('platform')], cli);
    if (!POSIX) return { ok: install.status === 0, skip: install.status === 0, note: 'the warm server is unix-only; reinstall only' };
    const binary = fileIdentity(ctx.nativeBinary(cli, 'project'));
    const sameBytes = Boolean(binary && upgradedBinary) && binary.path === upgradedBinary.path && binary.sha256 === upgradedBinary.sha256;
    const newFile = Boolean(binary && upgradedBinary) && (binary.ino !== upgradedBinary.ino || binary.mtimeMs !== upgradedBinary.mtimeMs);
    const before = ctx.listDaemons(dirs.tmp);
    const search = ctx.cliLocalSearch(bin);
    const { reused, started } = daemonDelta(before, ctx.listDaemons(dirs.tmp));
    return {
      ok: install.status === 0 && sameBytes && newFile && search.ok && reused.length === 0 && started.length > 0,
      note: `binary ${sameBytes ? 'same path and bytes' : 'NOT the same path and bytes'}, ${newFile ? 'a new file' : 'the same file (npm did not rewrite it)'}; ` +
        `daemons alive before ${before.length} (${before.map(entry => entry.pid).join(',')}); reused ${reused.length}; started ${started.map(entry => entry.pid).join(',') || 'none'}`,
    };
  });
}

export async function omitChecks(ctx, { to, platformName }) {
  const { step, npm, exec, tgz } = ctx;
  await step('registry.cli', `npm install <${ctx.tarballs.mcp}> alone: npm resolves its ${platformName}@${to} pin from the registry`, () => {
    const dir = ctx.newProject('registry-cli');
    const install = npm(['install', tgz('mcp')], dir);
    const present = existsSync(packageDir(dir, platformName, 'project'));
    const run = exec(binPath(dir, LAUNCHER_BIN, 'project'), ['--version'], { timeoutMs: 300_000 });
    const verdict = present ? { ok: reportsVersion(run.stdout, to), kind: 'installed', note: `--version '${run.stdout.trim()}'` } : fallbackVerdict(run, to, platformName);
    return { ok: install.status === 0 && verdict.ok, note: `${present ? 'registry served the platform package' : 'npm skipped the unresolvable optional pin'}; ${verdict.kind}: ${verdict.note}` };
  });
  await step('omit.cli', `npm install --omit=optional <${ctx.tarballs.mcp}>, then ${LAUNCHER_BIN} --version`, () => {
    const dir = ctx.newProject('omit-cli');
    const install = npm(['install', '--omit=optional', tgz('mcp')], dir);
    const present = existsSync(packageDir(dir, platformName, 'project'));
    const verdict = fallbackVerdict(exec(binPath(dir, LAUNCHER_BIN, 'project'), ['--version'], { timeoutMs: 300_000 }), to, platformName);
    return { ok: install.status === 0 && !present && verdict.ok, note: `${present ? 'platform package installed anyway; ' : ''}${verdict.kind}: ${verdict.note}` };
  });
  await step('omit.mcp', `npm install --omit=optional <${ctx.tarballs.mcp}>, then MCP initialize (bare)`, async () => {
    const dir = ctx.newProject('omit-mcp');
    const install = npm(['install', '--omit=optional', tgz('mcp')], dir);
    const session = ctx.startMcp(dir, 'project');
    const started = Date.now();
    const init = await session.initialize(300_000);
    const exit = await session.close();
    const message = init.error?.message ?? '';
    const fetched = sameVersion(init.result?.serverInfo?.version ?? '', to);
    const clear = !init.timedOut && message.includes(platformName) && /not installed/i.test(message);
    ctx.current.commands.push({ command: `${session.command} (initialize)`, reply: init, exit, stderr: session.stderr.slice(0, 1500) });
    return {
      ok: install.status === 0 && (fetched || clear),
      note: `${fetched ? 'registry fallback fetched the binary' : clear ? 'initialize answered with a clear error' : 'unclear'} in ${Date.now() - started} ms: ${excerpt(message || JSON.stringify(init), 300)}`,
    };
  });
}
