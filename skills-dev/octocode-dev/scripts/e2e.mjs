#!/usr/bin/env node
// End-to-end checks of every tool on one binary, through the CLI and one MCP session, against oracles that do
// not come from Octocode (the fixture text, `gh api`, the npm registry, OSV). RFC:
// .octocode/octocode-rfc-generator/2026-12-03-tool-e2e-checks/RFC.md; the cases are in ./e2e/.
import {
  DIRECT_TOOL_DEFINITIONS,
  publishedRowSchema,
} from '@octocodeai/config/schema';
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
  summarize,
} from './e2e/harness.mjs';
import { fixtureBinary } from './e2e/workers.mjs';
import { writeFixtures } from './e2e/fixtures.mjs';
import { recoveryCases } from './e2e/recovery.mjs';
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
release). Paired cases compare CLI and MCP on every page they read. The graph uses its CLI. Access probes
test each surface separately. Oracles include fixture text, \`gh api\`, the npm registry and OSV.

  --tier local   local tools, surface and settings, clasify without billing, the graph CLI; offline (default)
  --tier github  GitHub readers, artifactSearch, securityCheck, ghCloneRepo; provider answers come from the tape
                 (\`dev tape\`), and one it does not hold is asked once (needs \`gh auth token\` and the network)
  --tier all     both
  --only A,B     only these tools or groups, e.g. --only releases for registry-to-Git checks (no coverage gate)
  --offline      fail on an answer the tape does not hold instead of asking for it
  --live         ask the providers for everything: the check that what is recorded is still true
  --keep         keep the run's home, workspace and temp folders (the ledger is always kept)

Writes .octocode/tmp/e2e/<run>/ledger.json (every call, both replies' parity, every check) and prints one row per
tool. Every listed operation and view needs an accepted result. The full tier also detects tools with no cases.
Exit codes: 0 every check passed; 1 a check failed; 2 a check could not run here (no server, token or key), or
bad arguments.`;

export const TIERS = {
  local: [
    ...localCases,
    ...recoveryCases,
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
  const source = path.resolve(values.bin ?? stagedBinary());
  if (!fs.existsSync(source))
    return (
      console.error(
        `${source} does not exist: run \`dev build:dev\` or pass --bin <pin>`
      ),
      2
    );
  try {
    if (!fs.statSync(source).isFile()) throw new Error('expected a file');
    fs.accessSync(source, fs.constants.X_OK);
  } catch {
    return (
      console.error(`--bin requires an executable file, got ${source}`),
      2
    );
  }
  const only = values.only ? new Set(values.only.split(',')) : undefined;
  const cases = (
    values.tier === 'all'
      ? [...TIERS.local, ...TIERS.github]
      : TIERS[values.tier]
  ).filter(([tool]) => !only || only.has(tool));
  if (!cases.length) return (console.error('the selection matches no case'), 2);

  const dirs = runDirectory();
  const { bin, drain } = fixtureBinary(source, dirs.tmp);
  const digest = sha256(bin);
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
  // A live MCP definition can populate the CLI's saved-answer cache
  // before its language server starts. Compare independent LSP sessions
  // against the same files. Deliberate cursor transfers still use env.
  const lspCliEnv = {
    ...env,
    OCTOCODE_HOME: fs.mkdtempSync(path.join(dirs.tmp, 'lsp-cli-')),
  };
  const run = new Run({
    bin,
    env,
    lspCliEnv,
    cwd: dirs.work,
    mcp,
    tools: listed,
  });
  console.log(
    `e2e: ${version}, sha256 ${digest.slice(0, 12)}, tier ${values.tier}, ${cases.length} cases, ${dirs.dir}`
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
    const coverage = only
      ? []
      : uncovered(run, run.tools, cases, {
          all: values.tier === 'all',
          // A CLI-only tool or one enabled in a separate session still
          // needs positive coverage of its own selectors.
          registered: DIRECT_TOOL_DEFINITIONS.filter(
            definition => !run.tools.some(t => t.name === definition.name)
          ).map(definition => ({
            name: definition.name,
            inputSchema: publishedRowSchema(definition),
          })),
        });
    if (coverage.length)
      await run.case(
        'coverage',
        'every listed tool, operation and view returns a result',
        async r => {
          for (const { tool, key, value } of coverage)
            r.check(
              `${tool} ${key} ${value} is exercised`,
              false,
              'no accepted result for this selection'
            );
        }
      );
  } finally {
    const exited = await mcp.close();
    run.cleanup = { mcpExitedOnClose: exited, warmServerDrained: false };
    try {
      await drain();
      run.cleanup.warmServerDrained = true;
    } catch (error) {
      run.cleanup.error = error.message;
      console.error('Fixture server cleanup failed:', error.message);
    } finally {
      run.providers = await tape?.close();
    }
  }
  const summary = summarize(run.cases);
  fs.writeFileSync(
    path.join(dirs.dir, 'ledger.json'),
    JSON.stringify(
      {
        binary: { path: source, version, sha256: digest },
        tier: values.tier,
        accepted: Object.fromEntries(
          [...run.sent].map(([tool, { operation, view }]) => [
            tool,
            {
              operations: [...operation].sort(),
              views: [...view].sort(),
            },
          ])
        ),
        cases: run.cases,
        cleanup: run.cleanup,
        providers: run.providers ?? (values.tier === 'local' ? 'none' : 'live'),
        summary,
      },
      null,
      1
    )
  );
  if (!values.keep && run.cleanup.warmServerDrained)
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
  if (!run.cleanup.warmServerDrained) return 1;
  if (
    values.offline &&
    (run.providers?.missing.length || run.providers?.denied.length)
  )
    return 1;
  return summary.failed ? 1 : summary.unverified ? 2 : 0;
}

/** Each listed selector without an accepted result, including tools with no selectors. */
export function uncovered(
  run,
  listed,
  cases,
  { all = false, registered = [] } = {}
) {
  const tools = new Set(cases.map(([tool]) => tool));
  const candidates = all ? [...listed, ...registered] : listed;
  return candidates
    .filter(tool => all || tools.has(tool.name))
    .flatMap(tool => {
      const values = selectorValues(tool.inputSchema);
      const sent = run.sent.get(tool.name) ?? {
        operation: new Set(),
        view: new Set(),
      };
      const missing = ['operation', 'view'].flatMap(key =>
        values[key]
          .filter(value => !sent[key].has(value))
          .map(value => ({ tool: tool.name, key, value }))
      );
      if (!run.sent.has(tool.name))
        missing.push({
          tool: tool.name,
          key: 'tool',
          value: 'positive execution',
        });
      return missing;
    });
}

if (isMainModule(import.meta.url)) process.exitCode = await main();
