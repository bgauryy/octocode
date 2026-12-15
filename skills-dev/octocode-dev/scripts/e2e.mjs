#!/usr/bin/env node
// End-to-end checks of every tool on one binary, through the CLI and one MCP session, against oracles that do
// not come from Octocode (the fixture text, `gh api`, the npm registry, OSV). RFC:
// .octocode/octocode-rfc-generator/2026-12-03-tool-e2e-checks/RFC.md; the cases are in ./e2e/.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { isMainModule } from './lib/entrypoint.mjs';
import { stagedBinary } from './pin.mjs';
import { githubToken } from './lib/github-token.mjs';
import { serveTape, tapeSummary } from './providers/tape.mjs';
import {
  Run,
  environment,
  mcpSession,
  runDirectory,
  selectorValues,
  sha256,
  stopProcessesNaming,
  summarize,
} from './e2e/harness.mjs';
import { writeFixtures } from './e2e/fixtures.mjs';
import { localCases } from './e2e/local.mjs';
import { githubCases } from './e2e/github.mjs';
import { releaseCases } from './e2e/releases.mjs';
import { scorecardCases } from './e2e/scorecard.mjs';
import { ghHistoryCases } from './e2e/gh-history.mjs';
import { localRankingCases } from './e2e/local-ranking.mjs';
import { graphMapCases } from './e2e/graph-map.mjs';
import { surfaceCases } from './e2e/surface.mjs';
import { securityCases } from './e2e/security.mjs';

const HELP = `Usage: node skills-dev/octocode-dev/scripts/e2e.mjs [--bin <binary>] [--tier local|github|all] [--only tool,...] [--offline|--live] [--keep]   (\`dev e2e\`)

Runs every tool's end-to-end cases on one binary (default: the staged host build; pass a \`dev pin\` path for a
release): each call through one MCP session and through the CLI, parity between them, every top-level next
walked (dev walk), answers compared with the fixture text, \`gh api\`, the npm registry or OSV.

  --tier local   local tools, surface and settings, clasify without billing, the graph CLI; offline (default)
  --tier github  GitHub readers, artifactSearch, securityCheck, ghCloneRepo; provider answers come from the tape
                 (\`dev tape\`), and one it does not hold is asked once (needs \`gh auth token\` and the network)
  --tier all     both
  --only A,B     only these tools or groups, e.g. --only releases for registry-to-Git checks (no coverage gate)
  --offline      fail on an answer the tape does not hold instead of asking for it
  --live         ask the providers for everything: the check that what is recorded is still true
  --keep         keep the run's home, workspace and temp folders (the ledger is always kept)

Writes .octocode/tmp/e2e/<run>/ledger.json (every call, both replies' parity, every check) and prints one row per
tool. Every operation and view value a tool lists must be sent by some case, or the run fails naming it.
Exit codes: 0 every check passed; 1 a check failed; 2 a check could not run here (no server, token or key), or
bad arguments.`;

const TIERS = {
  local: [
    ...localCases,
    ...localRankingCases,
    ...surfaceCases,
    ...securityCases,
    ...graphMapCases,
  ],
  github: [
    ...githubCases,
    ...ghHistoryCases,
    ...scorecardCases,
    ...releaseCases,
  ],
};

export async function main(argv = process.argv.slice(2)) {
  const { values } = parseArgs({
    args: argv,
    options: {
      bin: { type: 'string' },
      tier: { type: 'string', default: 'local' },
      only: { type: 'string' },
      offline: { type: 'boolean', default: false },
      live: { type: 'boolean', default: false },
      keep: { type: 'boolean', default: false },
      help: { type: 'boolean', short: 'h' },
    },
  });
  if (values.help) return (console.log(HELP), 0);
  if (values.offline && values.live)
    return (console.error('--offline and --live exclude each other'), 2);
  if (!['local', 'github', 'all'].includes(values.tier))
    return (
      console.error(`--tier takes local, github or all, not ${values.tier}`),
      2
    );
  const bin = path.resolve(values.bin ?? stagedBinary());
  if (!fs.existsSync(bin))
    return (
      console.error(
        `${bin} does not exist: run \`dev build:dev\` or pass --bin <pin>`
      ),
      2
    );
  const only = values.only ? new Set(values.only.split(',')) : undefined;
  const cases = (
    values.tier === 'all'
      ? [...TIERS.local, ...TIERS.github]
      : TIERS[values.tier]
  ).filter(([tool]) => !only || only.has(tool));
  if (!cases.length) return (console.error('the selection matches no case'), 2);

  const dirs = runDirectory();
  writeFixtures(dirs.work);
  const mode = values.offline ? 'offline' : 'auto';
  const tape =
    values.tier === 'local' || values.live
      ? undefined
      : await serveTape({ tmp: dirs.tmp, mode });
  // The checks' own look at a provider (`gh api`, the registries) is recorded beside the tools'.
  if (tape) process.env.OCTOCODE_TAPE = mode;
  const token =
    values.tier === 'local'
      ? undefined
      : (tape?.env.GITHUB_TOKEN ?? githubToken());
  const env = environment({
    ...dirs,
    extra: {
      OCTOCODE_TOOLS_PRESET: 'full',
      OCTOCODE_ENABLE_SECURITY: 'true',
      OCTOCODE_ENABLE_CLONE: 'true',
      ...(token ? { GITHUB_TOKEN: token } : {}),
      ...tape?.env,
    },
  });
  const version = spawnSync(bin, ['--version'], {
    encoding: 'utf8',
    env,
  }).stdout.trim();
  const mcp = await mcpSession(bin, { env, cwd: dirs.work });
  const listed = (await mcp.request('tools/list', {})).result.tools;
  const run = new Run({ bin, env, cwd: dirs.work, mcp, tools: listed });
  console.log(
    `e2e: ${version}, sha256 ${sha256(bin).slice(0, 12)}, tier ${values.tier}, ${cases.length} cases, ${dirs.dir}`
  );
  try {
    for (const [tool, id, fn] of cases) {
      if (
        values.tier !== 'local' &&
        !token &&
        TIERS.github.some(([t, i]) => t === tool && i === id)
      ) {
        await run.case(tool, id, async r =>
          r.unverified('GitHub tier', 'no `gh auth token`')
        );
        continue;
      }
      await run.case(tool, id, fn);
      const entry = run.cases.at(-1);
      const failed = Object.values(entry.checks).filter(
        check => !check.ok
      ).length;
      console.log(
        `  ${failed ? 'FAIL' : entry.unverified.length ? 'skip' : 'ok  '} ${tool.padEnd(16)} ${id} (${Object.keys(entry.checks).length} checks, ${entry.calls.length} calls, ${entry.ms} ms)`
      );
    }
    const coverage = only ? [] : uncovered(run, listed, cases);
    if (coverage.length)
      await run.case(
        'coverage',
        'every listed operation and view is sent',
        async r => {
          for (const { tool, key, value } of coverage)
            r.check(
              `${tool} ${key} ${value} is exercised`,
              false,
              'no case sends it'
            );
        }
      );
  } finally {
    const exited = await mcp.close();
    // The CLI's warm server outlives the calls; its own command drains it (its socket may sit outside the run
    // folder when the run's temp path is too long for a socket name). Language servers it started are matched
    // by the run folder they read.
    const drained =
      spawnSync(bin, ['cache', 'clear', '--json'], {
        cwd: dirs.work,
        env,
        encoding: 'utf8',
      }).status === 0;
    // The tape's process names the run folder too: it reports and ends before the sweep.
    run.providers = await tape?.close();
    const stopped = stopProcessesNaming(dirs.dir);
    run.cleanup = {
      mcpExitedOnClose: exited,
      warmServerDrained: drained,
      stoppedPids: stopped,
    };
  }
  const summary = summarize(run.cases);
  fs.writeFileSync(
    path.join(dirs.dir, 'ledger.json'),
    JSON.stringify(
      {
        binary: { path: bin, version, sha256: sha256(bin) },
        tier: values.tier,
        cases: run.cases,
        cleanup: run.cleanup,
        providers: run.providers ?? (values.tier === 'local' ? 'none' : 'live'),
        summary,
      },
      null,
      1
    )
  );
  if (!values.keep)
    for (const part of ['home', 'work', 'tmp'])
      fs.rmSync(path.join(dirs.dir, part), { recursive: true, force: true });
  console.log(
    `\n${'tool'.padEnd(18)}${'cases'.padStart(6)}${'calls'.padStart(7)}${'checks'.padStart(8)}${'failed'.padStart(8)}${'unverified'.padStart(12)}`
  );
  for (const row of summary.rows)
    console.log(
      `${row.tool.padEnd(18)}${String(row.cases).padStart(6)}${String(row.calls).padStart(7)}${String(row.checks).padStart(8)}${String(row.failed).padStart(8)}${String(row.unverified).padStart(12)}`
    );
  for (const entry of run.cases) {
    for (const [name, check] of Object.entries(entry.checks))
      if (!check.ok)
        console.log(
          `FAIL ${entry.tool} · ${entry.id} · ${name}\n     ${check.evidence}`
        );
    for (const item of entry.unverified)
      console.log(
        `UNVERIFIED ${entry.tool} · ${entry.id} · ${item.name}: ${item.why}`
      );
  }
  if (run.providers) console.log(`\n${tapeSummary(run.providers)}`);
  console.log(`\nledger: ${path.join(dirs.dir, 'ledger.json')}`);
  return summary.failed ? 1 : summary.unverified ? 2 : 0;
}

/** Each operation and view value a run's tools list that no call sent. */
export function uncovered(run, listed, cases) {
  const tools = new Set(cases.map(([tool]) => tool));
  return listed
    .filter(tool => tools.has(tool.name))
    .flatMap(tool => {
      const values = selectorValues(tool.inputSchema);
      const sent = run.sent.get(tool.name) ?? {
        operation: new Set(),
        view: new Set(),
      };
      return ['operation', 'view'].flatMap(key =>
        values[key]
          .filter(value => !sent[key].has(value))
          .map(value => ({ tool: tool.name, key, value }))
      );
    });
}

if (isMainModule(import.meta.url)) process.exitCode = await main();
