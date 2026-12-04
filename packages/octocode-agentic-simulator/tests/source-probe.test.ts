// Run with: SOURCE_ROOT=/path/to/pinned/checkout bun test tests/source-probe.test.ts
// Real source is imported unchanged. Only settings access and ASCII display helpers are mocked.
import { test, expect, mock, afterAll } from 'bun:test';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { mkdir } from 'node:fs/promises';
const scratch = new URL(
  '../../../.octocode/tmp/agentic-simulator/',
  import.meta.url
);
await mkdir(scratch, { recursive: true });
const tmpdir = () => scratch.pathname;
import path from 'node:path';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { Simulator } from '../src/engine.mjs';
import { artifactFor } from '../src/context.mjs';
import { policies } from '../src/schema.mjs';
const root = process.env.SOURCE_ROOT;
if (!root) throw new Error('SOURCE_ROOT must point to the pinned checkout');
const sha = execFileSync('git', ['rev-parse', 'HEAD'], {
  cwd: root,
  encoding: 'utf8',
}).trim();
if (sha !== '2e32ac5a8b436274a2b70de6c239714cc57a391b')
  throw new Error(`Unexpected source revision: ${sha}`);
const source = (file: string) =>
  path.join(root, 'packages/coding-agent/src', file);
mock.module(source('session/settings.ts'), () => ({
  cfgSessionMaxCost: {
    get: (s: { maxCost: number }) => s.maxCost,
    listen: () => () => {},
  },
  cfgSessionWarnCost: { get: () => undefined },
}));
const utilsPackage: string = JSON.parse(
  await readFile(path.join(root, 'packages/utils/package.json'), 'utf8')
).name;
mock.module(utilsPackage, () => ({
  formatBytes: (n: number) => `${n}B`,
  materializeString: (s: string) => s,
  sanitizeText: (s: string) => s,
}));
mock.module(source('utils/sixel-passthrough.ts'), () => ({
  sanitizeWithOptionalSixelPassthrough: (s: string, f: (s: string) => string) =>
    f(s),
}));
mock.module(source('tools/output-meta-format.ts'), () => ({
  formatRawOutputNotice: (id: string) => `Read local://${id}.log`,
}));
const { CostGate, guardStreamFn } = await import(
  source('session/cost-gate.ts')
);
const { OutputSink } = await import(source('tools/streaming-output.ts'));
const results: Record<string, unknown>[] = [];
test('real CostGate admits two outstanding streams beyond the nominal cap; next call is refused', async () => {
  const gate = new CostGate({ maxCost: 1 }, 0, () => {});
  const completions: Array<(value: unknown) => void> = [];
  let calls = 0;
  const provider = () => {
    calls++;
    const response = new Promise(resolve => completions.push(resolve));
    return { result: () => response };
  };
  const guarded = guardStreamFn(provider, () => gate);
  const a = await guarded({}, {}),
    b = await guarded({}, {});
  expect(calls).toBe(2);
  expect(gate.spent).toBe(0);
  completions[0]({ usage: { cost: { total: 0.75 } } });
  completions[1]({ usage: { cost: { total: 0.75 } } });
  await Promise.all([a.result(), b.result()]);
  await Promise.resolve();
  expect(gate.spent).toBe(1.5);
  expect(gate.check()).toBeDefined();
  await expect(guarded({}, {})).rejects.toThrow('Cost cap reached');
  expect(calls).toBe(2);
  const model = new Simulator({
    version: 1,
    name: 'Cost probe',
    agents: [{ id: 'a' }, { id: 'b' }],
    nodes: [
      { id: 'a', agent: 'a', type: 'llm', output: 500 },
      { id: 'b', agent: 'b', type: 'llm', output: 500 },
    ],
    policies: {
      inputPrice: 0,
      cachedPrice: 0,
      outputPrice: 1500,
      budget: 1,
      budgetMode: 'postpaid',
    },
  }).run();
  expect(model.metrics.requests).toBe(calls);
  expect(model.metrics.cost).toBe(gate.spent);
  results.push({
    id: 'cost',
    hypothesis: 'A $1 maxCost prevents total spend above $1',
    observed: 'Two $0.75 streams admitted; $1.50 spent; next request refused',
    verdict: 'Refuted: documented postpaid threshold, not a hard ceiling',
    cap: 1,
    admitted: calls,
    spent: gate.spent,
    modelMatch: true,
    source: 'session/cost-gate.ts',
    line: 112,
  });
});
test('real OutputSink loses a middle sentinel under a finite cap and retains it when cap is zero', async () => {
  const dir = await mkdtemp(path.join(tmpdir(), 'source-probe-'));
  const sentinel = 'DECISIVE_EVIDENCE';
  const payload =
    'H'.repeat(250) + sentinel + 'T'.repeat(250 - sentinel.length);
  try {
    for (const cap of [128, 0]) {
      const file = path.join(dir, `capture-${cap}.log`);
      const sink = new OutputSink({
        spillThreshold: 32,
        maxColumns: 0,
        artifactMaxBytes: cap,
        allocateArtifact: async () => ({ id: `probe-${cap}`, path: file }),
      });
      sink.push(payload);
      const summary = await sink.dump();
      const artifact = await readFile(file, 'utf8');
      const survived = artifact.includes(sentinel);
      expect(survived).toBe(cap === 0);
      expect(summary.artifactId).toBe(`probe-${cap}`);
      expect(summary.output.includes(sentinel)).toBe(false);
      if (cap) expect(summary.artifactElidedBytes).toBe(payload.length - cap);
      else expect(summary.artifactElidedBytes).toBeUndefined();
      const model = artifactFor(
        { id: 'probe', tokens: 500, evidence: ['sentinel'] },
        { ...policies, artifactCap: cap }
      );
      expect(model.evidence.includes('sentinel')).toBe(survived);
      results.push({
        id: `artifact-${cap}`,
        hypothesis: cap
          ? 'An artifact handle implies the original evidence is recoverable'
          : 'A zero artifact cap means capture failed',
        observed: `${payload.length} source bytes; ${summary.artifactElidedBytes ?? 0} omitted; sentinel ${survived ? 'retained' : 'absent'}`,
        verdict: cap
          ? 'Refuted: valid handle points to a lossy sample'
          : 'Refuted: the source uses zero for unlimited capture',
        sourceBytes: payload.length,
        capBytes: cap,
        omittedBytes: summary.artifactElidedBytes ?? 0,
        survived,
        modelMatch: true,
        source: 'tools/streaming-output.ts',
        line: 1323,
      });
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
test('real OutputSink file-open failure suppresses its artifact handle', async () => {
  const dir = await mkdtemp(path.join(tmpdir(), 'capture-failure-'));
  try {
    const sink = new OutputSink({
      spillThreshold: 32,
      allocateArtifact: async () => ({ id: 'broken', path: dir }),
    });
    sink.push('x'.repeat(500));
    const summary = await sink.dump();
    expect(summary.artifactId).toBeUndefined();
    expect(summary.artifactError).toBeDefined();
    const model = artifactFor(
      { id: 'probe', tokens: 500, evidence: ['sentinel'] },
      { ...policies, captureFailure: true }
    );
    expect(model.status).toBe('failed');
    results.push({
      id: 'capture-failure',
      hypothesis:
        'Capture failure is exposed instead of advertising a complete artifact',
      observed: `Directory used as a file; artifactId absent; artifactError=${summary.artifactError}`,
      verdict: 'Supported in this injected failure',
      modelMatch: true,
      source: 'tools/streaming-output.ts',
      line: 1643,
    });
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
afterAll(async () => {
  const hashes = Object.fromEntries(
    await Promise.all(
      ['session/cost-gate.ts', 'tools/streaming-output.ts'].map(async file => [
        file,
        createHash('sha256')
          .update(await readFile(source(file)))
          .digest('hex'),
      ])
    )
  );
  await writeFile(
    new URL('source-probe-results.json', scratch),
    `${JSON.stringify(
      {
        commit: sha,
        scope:
          'Isolated unmodified source modules; settings and ASCII presentation dependencies mocked; no provider calls',
        mapping:
          '500 ASCII bytes mapped to 500 abstract simulator units for retention only; not a tokenizer equivalence',
        hashes,
        results,
      },
      null,
      2
    )}\n`
  );
});
