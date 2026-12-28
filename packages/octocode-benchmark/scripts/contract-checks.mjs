// Compare installed schemas to generated contracts and replay only the ledger's validation.
import { fixtureBinary } from '../../../skills-dev/octocode-dev/scripts/e2e/workers.mjs';
import { ROOT } from '../../../skills-dev/octocode-dev/scripts/lib/workspaces.mjs';
import { validateLedger } from './tool-ratings.mjs';
import { join, resolve } from 'node:path';
import {
  mcpSession,
  environment,
  sha256,
} from '../../../skills-dev/octocode-dev/scripts/e2e/harness.mjs';
import {
  DIRECT_TOOL_DEFINITIONS as defs,
  selectedRowSchemas,
  publishedInputSchema,
} from '@octocodeai/config/schema';
import { readFileSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { isDeepStrictEqual as same, parseArgs } from 'node:util';
import assert from 'node:assert/strict';
import Ajv from 'ajv/dist/2020.js';
const read = f => JSON.parse(readFileSync(f));
async function verify(bin, ledger, home) {
  const digest = sha256(bin);
  const env = environment({
    home,
    work: home,
    tmp: home,
    extra: {
      HOME: home,
      GITHUB_TOKEN: 'synthetic',
      OCTOCODE_NATIVE_BIN: bin,
      OCTOCODE_TYPESAFE_KEY: 'synthetic-preview-key',
      OCTOCODE_TOOLS_PRESET: 'full',
      OCTOCODE_ENABLE_CLONE: 'true',
      OCTOCODE_ENABLE_SECURITY: 'true',
    },
  });
  const version = execFileSync(bin, ['--version'], {
    env,
    encoding: 'utf8',
  }).trim();
  validateLedger(ledger, { version, sha256: digest });
  const calls = ledger.cases.flatMap(c => c.calls);
  const run = (cmd, args) =>
    JSON.parse(
      execFileSync(cmd, args, {
        env,
        maxBuffer: 16000000,
        timeout: 60000,
        stdio: ['ignore', 'pipe', 'pipe'],
      })
    );
  const cli = (n, args) => {
    const flags = ['schema', n, ...args, '--json'];
    return n.startsWith('graph')
      ? run(process.execPath, [
          join(ROOT, 'packages/octocode-graph/bin/octocode-graph.mjs'),
          ...flags,
        ])
      : run(bin, flags);
  };
  const session = await mcpSession(bin, { env, cwd: home, timeoutMs: 45000 });
  let listed, details;
  try {
    listed = (await session.request('tools/list', {})).result.tools;
    const uri =
      'octocode://contract/tools/' + listed.map(t => t.name).join(',');
    details = JSON.parse(
      (await session.request('resources/read', { uri })).result.contents[0].text
    );
  } finally {
    await session.close();
  }
  assert.deepEqual(
    listed.map(t => t.name).sort(),
    defs
      .filter(t => !t.name.startsWith('graph'))
      .map(t => t.name)
      .sort()
  );
  const compile = s =>
    new Ajv({
      strict: false,
      inlineRefs: false,
      validateFormats: false,
    }).compile(s);
  const report = { native: digest, summary: [], errors: [] };
  const p = read(
    join(ROOT, 'packages/octocode-config/contract/cli-presentation.json')
  );
  const check = (c, n, what) => {
    if (!c) report.errors.push({ name: n, mismatch: what });
  };
  for (const t of defs) {
    const n = t.name,
      full = cli(n, ['--view', 'full']),
      brief = listed.find(x => x.name === n),
      mcp = details.find(x => x.name === n),
      generated = p.tools.find(x => x.name === n);
    check(
      same(full.views.output.fields, generated.output),
      n,
      'output field guide'
    );
    check(
      same(full.views.query.querySchema, generated.views.query.querySchema),
      n,
      'query row'
    );
    check(
      same(full.inputSchema, publishedInputSchema(t, undefined, 'full')),
      n,
      'full input'
    );
    check(
      same(full.views.variants.variants, generated.views.variants.variants),
      n,
      'examples'
    );
    if (!n.startsWith('graph')) {
      check(
        same(mcp?.inputSchema, full.inputSchema) &&
          same(mcp?.outputSchema, full.outputSchema),
        n,
        'MCP and CLI full'
      );
      check(
        same(brief?.inputSchema, publishedInputSchema(t)),
        n,
        'MCP listing'
      );
    }
    const a = compile(full.inputSchema),
      b = compile(full.outputSchema);
    const examples = full.views.variants.variants;
    for (const { example } of examples) {
      const input = { queries: [example] };
      check(
        t.inputSchema.safeParse(input).success && a(input),
        n,
        'example ' + JSON.stringify(Object.keys(example))
      );
    }
    const selected = selectedRowSchemas(t);
    for (const [key, expected] of Object.entries(selected)) {
      const actual = cli(n, ['--view', 'query', '--select', key]).querySchema;
      compile(actual);
      check(same(actual, expected), n, key);
    }
    const group = calls.filter(c => c.tool === n),
      good = group.filter(c => t.inputSchema.safeParse(c.input).success),
      replies = group.filter(c => c.reply?.results);
    check(good.length > 0 && good.every(c => a(c.input)), n, 'valid inputs');
    check(
      replies.length > 0 && replies.every(c => b(c.reply)),
      n,
      'canonical outputs'
    );
    report.summary.push({
      name: n,
      interface: brief ? 'CLI and MCP' : 'Graph CLI',
      variants: examples.length,
      selectors: Object.keys(selected).length,
      validInputs: good.length,
      results: replies.length,
      paired: group.filter(c => c.parity === true).length,
      fullDefinitionBytes: mcp ? Buffer.byteLength(JSON.stringify(mcp)) : null,
    });
  }
  const totals = {};
  for (const k of ['variants', 'selectors', 'validInputs', 'results', 'paired'])
    totals[k] = report.summary.reduce((s, t) => s + t[k], 0);
  report.totals = totals;
  assert.deepEqual(report.errors, []);
  return report;
}

const {
  values: { bin, ledger },
} = parseArgs({
  options: { bin: { type: 'string' }, ledger: { type: 'string' } },
});
assert(bin && ledger, 'Use --bin <pin> --ledger <offline-ledger.json>');
const parent = join(ROOT, '.octocode', 'tmp', 'bench-contracts');
mkdirSync(parent, { recursive: true });
const home = mkdtempSync(join(parent, 'run-'));
try {
  const fixture = fixtureBinary(resolve(bin), home);
  try {
    const report = await verify(fixture.bin, read(ledger), home);
    console.log(JSON.stringify(report, null, 2));
  } finally {
    await fixture.drain();
  }
} finally {
  rmSync(home, { recursive: true, force: true });
}
