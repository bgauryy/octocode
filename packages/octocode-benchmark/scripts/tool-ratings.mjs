#!/usr/bin/env node
// node packages/octocode-benchmark/scripts/tool-ratings.mjs --bin <pin> --ledger <ledger.json> > tools.csv
// Replay the coverage accounting, never the ledger's inputs. Only fixed malformed probes reach the pin.
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { isDeepStrictEqual as same, parseArgs } from 'node:util';
import {
  DIRECT_TOOL_DEFINITIONS,
  publishedRowSchema,
} from '@octocodeai/config/schema';
import { isMainModule } from '../../../skills-dev/octocode-dev/scripts/lib/entrypoint.mjs';
import { ROOT } from '../../../skills-dev/octocode-dev/scripts/lib/workspaces.mjs';
import {
  Run,
  data,
  mcpSession,
  selectorValues,
  sha256,
  summarize,
} from '../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';
import { fixtureBinary } from '../../../skills-dev/octocode-dev/scripts/e2e/workers.mjs';
import { graphCli } from '../../../skills-dev/octocode-dev/scripts/e2e/graph-map.mjs';
import { TIERS } from '../../../skills-dev/octocode-dev/scripts/e2e.mjs';

// Include cross-tool checks even though their totals do not belong to any single tool.
export const caseIds = [...TIERS.local, ...TIERS.github].map(([tool, id]) => [
  tool,
  id,
]);
const graph = new Set(['graphBuild', 'graphQuery']);
const selectors = new Map(
  DIRECT_TOOL_DEFINITIONS.map(d => [
    d.name,
    selectorValues(publishedRowSchema(d)),
  ])
);
class RatingsError extends Error {}
function requireThat(ok, message) {
  if (!ok) throw new RatingsError(message);
}

export function validateLedger(ledger, pin) {
  const { cases, accepted, providers, cleanup, binary } = ledger;
  requireThat(
    binary.sha256 === pin.sha256 && binary.version === pin.version,
    'Ledger and binary differ'
  );
  const build = /^octocode-mcp (\d[\w.+-]*)$/.exec(pin.version)?.[1];
  requireThat(
    build && /^[a-f0-9]{64}$/.test(pin.sha256),
    'Invalid build identity'
  );
  requireThat(
    ledger.tier === 'all' &&
      providers?.recorded > 0 &&
      providers.live === 0 &&
      providers.missing.length === 0 &&
      providers.denied.length === 0 &&
      cleanup?.mcpExitedOnClose === true &&
      cleanup.warmServerDrained === true,
    'Need a clean offline all-tier run'
  );
  requireThat(
    same(
      cases.map(c => [c.tool, c.id]),
      caseIds
    ) && cases.every(c => Object.keys(c.checks).length > 0),
    'Incomplete case list'
  );
  const summary = summarize(cases);
  requireThat(
    !summary.failed && !summary.unverified && same(summary, ledger.summary),
    'Failed checks or stale summary'
  );
  const coverage = new Run({});
  const counts = new Map();
  for (const { calls } of cases)
    for (const { tool, input, reply } of calls) {
      requireThat(selectors.has(tool), 'Unknown call target');
      counts.set(tool, (counts.get(tool) ?? 0) + 1);
      coverage.record(tool, input, reply);
    }
  const tools = Object.keys(accepted);
  requireThat(
    tools.length === selectors.size && tools.every(name => selectors.has(name)),
    'Incomplete tool set'
  );
  return tools.map(tool => {
    const sent = coverage.sent.get(tool);
    const expected = selectors.get(tool);
    requireThat(
      sent &&
        summary.pagination[tool] &&
        same(accepted[tool], {
          operations: [...sent.operation].sort(),
          views: [...sent.view].sort(),
        }) &&
        expected.operation.every(op => sent.operation.has(op)) &&
        expected.view.every(v => sent.view.has(v)),
      `Missing positive coverage for ${tool}`
    );
    const group = graph.has(tool) ? 'graph' : tool;
    const { checks } = summary.rows.find(row => row.tool === group);
    return {
      build,
      tool,
      group,
      checks,
      calls: counts.get(tool),
      sha: pin.sha256,
    };
  });
}

const probes = [
  { queries: [null] },
  { queries: [] },
  { queries: [{ unexpected: true }] },
];
export function invalidInput(reply, failed) {
  const error = data(reply);
  return (
    failed === true &&
    error?.errorCode === 'invalidInput' &&
    error.errorClass === 'correctInput'
  );
}

export function ratingsCsv(rows, listing, rejected) {
  const bytes = new Map(
    listing.map(t => [t.name, Buffer.byteLength(JSON.stringify(t))])
  );
  requireThat(
    bytes.size === listing.length && bytes.size === rows.length - graph.size,
    'Unexpected MCP catalog'
  );
  const csv = [
    'build,tool,interface,rating,calls,checkGroup,checksPassed,checksTotal,rejectedInvalid,invalidTotal,listingBytes,nativeSha256',
  ];
  for (const { build, tool, group, checks, calls, sha } of rows) {
    const cli = graph.has(tool);
    requireThat(
      bytes.has(tool) !== cli && rejected.get(tool) === probes.length,
      `Incomplete listing or invalid-input checks for ${tool}`
    );
    csv.push(
      [
        build,
        tool,
        cli ? 'graph-cli' : 'mcp',
        'Pass',
        calls,
        group,
        checks,
        checks,
        rejected.get(tool),
        probes.length,
        bytes.get(tool),
        sha,
      ].join(',')
    );
  }
  return `${csv.join('\n')}\n`;
}

async function measure(bin, cwd, ledger) {
  const env = {
    PATH: process.env.PATH,
    HOME: cwd,
    TMPDIR: cwd,
    OCTOCODE_HOME: path.join(cwd, '.octocode'),
    OCTOCODE_LANE: process.env.OCTOCODE_LANE,
    GITHUB_TOKEN: 'synthetic',
    OCTOCODE_ENABLE_LOCAL: 'true',
    OCTOCODE_ENABLE_CLONE: 'true',
    OCTOCODE_ENABLE_SECURITY: 'true',
    OCTOCODE_TOOLS_PRESET: 'full',
    OCTOCODE_TYPESAFE_KEY: 'synthetic-preview-key',
  };
  const version = execFileSync(bin, ['--version'], {
    env,
    cwd,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
  const rows = validateLedger(ledger, { version, sha256: sha256(bin) });
  const mcp = await mcpSession(bin, { env, cwd });
  try {
    const listing = (await mcp.request('tools/list', {})).result.tools;
    const run = new Run({ bin, env, cwd, mcp, tools: listing });
    run.current = { checks: {}, calls: [] };
    const cli = graphCli(run);
    const rejected = new Map();
    for (const { tool } of rows) {
      let count = 0;
      for (const input of probes) {
        if (graph.has(tool)) {
          const reply = cli(tool, input, { allowRowErrors: true });
          if (invalidInput(reply, run.current.calls.at(-1).status === 2))
            count++;
        } else {
          const { result } = await mcp.request('tools/call', {
            name: tool,
            arguments: input,
          });
          if (invalidInput(JSON.parse(result.content[0].text), result.isError))
            count++;
        }
      }
      rejected.set(tool, count);
    }
    return ratingsCsv(rows, listing, rejected);
  } finally {
    requireThat(await mcp.close(), 'MCP cleanup failed');
  }
}

async function main() {
  const {
    values: { bin, ledger },
  } = parseArgs({
    options: { bin: { type: 'string' }, ledger: { type: 'string' } },
  });
  requireThat(
    bin && ledger,
    'Usage: tool-ratings.mjs --bin <pin> --ledger <ledger.json>'
  );
  const root = path.join(ROOT, '.octocode', 'tmp', 'bench-ratings');
  fs.mkdirSync(root, { recursive: true });
  const cwd = fs.mkdtempSync(path.join(root, 'ratings-'));
  try {
    const fixture = fixtureBinary(path.resolve(bin), cwd);
    try {
      return await measure(
        fixture.bin,
        cwd,
        JSON.parse(fs.readFileSync(ledger, 'utf8'))
      );
    } finally {
      await fixture.drain();
    }
  } finally {
    fs.rmSync(cwd, { recursive: true, force: true });
  }
}

if (isMainModule(import.meta.url)) {
  try {
    process.stdout.write(await main());
  } catch (error) {
    console.error(
      error instanceof RatingsError
        ? error.message
        : 'Unable to verify the ledger or run tool probes'
    );
    process.exitCode = 1;
  }
}
