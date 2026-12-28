// Regression tests for RFC T14 TypeScript half (G-BUG-1 through G-BUG-8) and T5 lsp.ts syntax guard.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { gzipSync } from 'node:zlib';
import { hasOutLock, withOutLock, withOutLockSync } from '../src/runtime/out-lock.ts';
import { readGraphFile, editedSince, sourceChanges } from '../src/runtime/query.ts';
import { fakeCatalog, tempDir } from './test-tmp.mjs';

const libUrl = new URL('../src/runtime/lib.ts', import.meta.url).href;
const lspUrl = new URL('../src/runtime/lsp.ts', import.meta.url).href;
const pipelineUrl = new URL('../src/runtime/pipeline.ts', import.meta.url).href;
const cacheUrl = new URL('../src/runtime/graph-cache.ts', import.meta.url).href;
const refreshUrl = new URL('../src/runtime/refresh.ts', import.meta.url).href;

test('G-BUG-1: cancelling one stdio request sends {"cancel": id} and leaves concurrent callers alive (including pre-Wave-2 fallback)', () => {
  const base = realpathSync(tempDir('t14-gbug1-'));
  const logFile = join(base, 'stdio.log');
  const fakeCli = join(base, 'stdio-cli.cjs');
  writeFileSync(
    fakeCli,
    `#!/usr/bin/env node
const { appendFileSync } = require('node:fs');
const { createInterface } = require('node:readline');
const args = process.argv.slice(2);
if (args[0] === 'serve' && args[1] === '--stdio') {
  appendFileSync(process.env.STDIO_LOG, 'worker-spawn\\n');
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', line => {
    if (!line.trim()) return;
    const req = JSON.parse(line);
    if (req.cancel !== undefined) {
      appendFileSync(process.env.STDIO_LOG, 'cancel:' + req.cancel + '\\n');
      if (process.env.SIMULATE_PRE_WAVE2 === '1') {
        // Pre-Wave-2 native binaries reject {"cancel": id} as a malformed StdioRequest with id: null.
        process.stdout.write(JSON.stringify({
          id: null,
          exit: 2,
          stdout: JSON.stringify({ error: 'malformed stdio JSON request: missing field id' }),
          stderr: '',
        }) + '\\n');
      }
      return;
    }
    const delay = req.input?.delayMs ?? 0;
    setTimeout(() => {
      process.stdout.write(JSON.stringify({
        id: req.id,
        exit: 0,
        stdout: JSON.stringify({ results: [{ index: 0, data: { label: req.input?.label ?? 'ok' } }] }),
        stderr: '',
      }) + '\\n');
    }, delay);
  });
}
`,
    { mode: 0o755 }
  );

  for (const preWave2 of ['0', '1']) {
    writeFileSync(logFile, '');
    const probe = join(base, `probe-${preWave2}.mjs`);
    writeFileSync(
      probe,
      `import assert from 'node:assert/strict';
import { closeStdioWorker, octocode, stdioWorkerPendingCount } from ${JSON.stringify(libUrl)};

const ac = new AbortController();
const slow1 = octocode(['graphQuery', '--json', JSON.stringify({ label: 'cancelled', delayMs: 200 })], { signal: ac.signal });
const slow2 = octocode(['graphQuery', '--json', JSON.stringify({ label: 'survivor', delayMs: 80 })]);
// Wait for async selectedCli() to submit both calls onto the stdio worker.
await new Promise(r => setTimeout(r, 10));
assert.equal(stdioWorkerPendingCount(), 2);

// Cancel ONLY slow1; slow2 MUST finish cleanly on the same stdio worker.
setTimeout(() => ac.abort(new Error('one-cancelled')), 20);
await assert.rejects(() => slow1, /one-cancelled/);
const res2 = await slow2;
assert.equal(res2.results[0].data.label, 'survivor');
assert.equal(stdioWorkerPendingCount(), 0);

// closeStdioWorker() without force drains an active call instead of killing it.
const active = octocode(['graphQuery', '--json', JSON.stringify({ label: 'drained', delayMs: 60 })]);
await new Promise(r => setTimeout(r, 10));
assert.equal(stdioWorkerPendingCount(), 1);
const closing = closeStdioWorker();
const drained = await active;
assert.equal(drained.results[0].data.label, 'drained');
await closing;
`
    );
    const run = spawnSync(process.execPath, [probe], {
      encoding: 'utf8',
      env: {
        ...process.env,
        OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
        OCTOCODE_GRAPH_STDIO: '1',
        OCTOCODE_HOME: join(base, 'home'),
        STDIO_LOG: logFile,
        SIMULATE_PRE_WAVE2: preWave2,
      },
    });
    assert.equal(run.status, 0, `preWave2=${preWave2}: ${run.stderr || run.stdout}`);
    const log = readFileSync(logFile, 'utf8').trim().split('\n');
    assert.equal(
      log.filter(l => l === 'worker-spawn').length,
      1,
      `expected single shared worker (preWave2=${preWave2}), got: ${log.join(', ')}`
    );
    assert.ok(
      log.some(l => l.startsWith('cancel:')),
      `expected cancel frame (preWave2=${preWave2})`
    );
  }
});

test('G-BUG-2: streaming progress frames, buffered stderr fallback, contract disk cache, headless --lsp off skips stitched.json, and aborted warmup does not hang', () => {
  const base = realpathSync(tempDir('t14-gbug2-'));
  const home = join(base, 'home');
  const root = join(base, 'repo');
  const logFile = join(base, 'calls.log');
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, 'a.ts'), 'export function a() { return 1; }\n');

  const fakeCli = join(base, 'fake-cli.cjs');
  writeFileSync(
    fakeCli,
    `#!/usr/bin/env node
const { appendFileSync } = require('node:fs');
const { createInterface } = require('node:readline');
const args = process.argv.slice(2);
if (process.env.CALL_LOG) appendFileSync(process.env.CALL_LOG, 'cli:' + args.slice(0, 3).join(' ') + '\\n');
if (args[0] === 'serve' && args[1] === '--stdio') {
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', line => {
    if (!line.trim()) return;
    const req = JSON.parse(line);
    if (req.cancel !== undefined) return;
    if (process.env.CALL_LOG) appendFileSync(process.env.CALL_LOG, 'stdio:' + req.tool + '\\n');
    if (req.tool === 'graphBuild') {
      if (process.env.BUFFERED_STDERR === '1') {
        process.stdout.write(JSON.stringify({
          id: req.id,
          exit: 0,
          stdout: JSON.stringify({ results: [{ index: 0, data: { graph: '20261222T120000Z-repo-111111', root: req.input.queries[0].path, counts: { nodes: 1, edges: 0 } } }] }),
          stderr: '# graphBuild: buffered line 1\\n# graphBuild: buffered line 2\\n',
        }) + '\\n');
        return;
      }
      process.stdout.write(JSON.stringify({ id: req.id, progress: '# graphBuild: parsed 1/1 files' }) + '\\n');
      process.stdout.write(JSON.stringify({ id: req.id, stderr: '# graphBuild: linking 1/1' }) + '\\n');
      process.stdout.write(JSON.stringify({
        id: req.id,
        exit: 0,
        stdout: JSON.stringify({ results: [{ index: 0, data: { graph: '20261222T120000Z-repo-111111', root: req.input.queries[0].path, counts: { nodes: 1, edges: 0 } } }] }),
      }) + '\\n');
      return;
    }
    if (req.tool === 'structureSearch') {
      process.stdout.write(JSON.stringify({
        id: req.id,
        exit: 0,
        stdout: JSON.stringify({ results: [{ index: 0, data: { files: [{ [req.input.queries[0].path + '/']: ['a.ts'] }] } }] }),
      }) + '\\n');
      return;
    }
    if (req.tool === 'graphQuery') {
      const q = req.input.queries[0];
      const rows = q.operation === 'find' ? [{ id: 'a.ts', kind: 'file', language: 'typescript' }]
        : q.operation === 'symbols' ? [{ id: 'a.ts#a', path: 'a.ts', symbolName: 'a', kind: 'function', line: 1, endLine: 1, exported: true }]
        : [];
      process.stdout.write(JSON.stringify({
        id: req.id,
        exit: 0,
        stdout: JSON.stringify({ results: [{ index: 0, data: { graph: { id: q.graph }, rows, fresh: true, analysisCurrent: true, summary: { health: {}, byDetector: {} } } }] }),
      }) + '\\n');
      return;
    }
    if (req.tool === 'lspSearch') {
      // Simulate slow warmup that never replies on its own.
      return;
    }
  });
  return;
}
${fakeCatalog}
const postArgs = process.argv.slice(2);
if (postArgs[0] === 'schema') {
  console.log(JSON.stringify({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } }));
}
`,
    { mode: 0o755 }
  );

  // 1. Streaming progress + headless --lsp off skips stitched.json / graph-ready + warms contract disk cache.
  const out1 = join(base, 'out1');
  const script1 = join(base, 'run1.mjs');
  writeFileSync(
    script1,
    `import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { closeStdioWorker } from ${JSON.stringify(libUrl)};
import { defaults, runPipeline } from ${JSON.stringify(pipelineUrl)};
const events = [];
await runPipeline({
  root: ${JSON.stringify(root)},
  out: ${JSON.stringify(out1)},
  opts: { ...defaults(), lsp: 'off' },
  emit: e => events.push(e),
});
assert.ok(events.some(e => e.type === 'chunk' && e.build === 'parsed 1/1 files'), 'streaming progress frame reached build event');
assert.ok(events.some(e => e.type === 'chunk' && e.build === 'linking 1/1'), 'streaming stderr frame reached build event');
assert.equal(events.filter(e => e.type === 'graph-ready').length, 0, 'headless --lsp off skips redundant graph-ready checkpoint');
assert.equal(events.filter(e => e.type === 'metrics').length, 1, 'computeMetrics runs once on headless --lsp off');
assert.equal(existsSync(${JSON.stringify(join(out1, 'data.json'))}), true);
assert.equal(existsSync(${JSON.stringify(join(out1, 'stitched.json'))}), false);
await closeStdioWorker();
`
  );
  const envBase = {
    ...process.env,
    OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
    OCTOCODE_GRAPH_STDIO: '1',
    OCTOCODE_GRAPH_CONTRACT_CACHE: '1',
    OCTOCODE_HOME: home,
    WORKSPACE_ROOT: root,
    CALL_LOG: logFile,
  };
  const r1 = spawnSync(process.execPath, [script1], { encoding: 'utf8', env: envBase });
  assert.equal(r1.status, 0, r1.stderr || r1.stdout);
  const log1 = readFileSync(logFile, 'utf8').trim().split('\n');
  assert.ok(log1.includes('stdio:graphBuild'), 'graphBuild ran over serve --stdio');

  // 2. Second process hits contract disk cache (0 pinned schema spawns) and forwards buffered stderr on pre-Wave-2 binary.
  writeFileSync(logFile, '');
  const out2 = join(base, 'out2');
  const script2 = join(base, 'run2.mjs');
  writeFileSync(
    script2,
    `import assert from 'node:assert/strict';
import { closeStdioWorker } from ${JSON.stringify(libUrl)};
import { defaults, runPipeline } from ${JSON.stringify(pipelineUrl)};
const events = [];
await runPipeline({
  root: ${JSON.stringify(root)},
  out: ${JSON.stringify(out2)},
  opts: { ...defaults(), lsp: 'off' },
  emit: e => events.push(e),
});
assert.ok(events.some(e => e.type === 'chunk' && e.build === 'buffered line 1'), 'pre-Wave-2 buffered stderr forwarded');
await closeStdioWorker();
`
  );
  const r2 = spawnSync(process.execPath, [script2], {
    encoding: 'utf8',
    env: { ...envBase, BUFFERED_STDERR: '1' },
  });
  assert.equal(r2.status, 0, r2.stderr || r2.stdout);
  const log2 = readFileSync(logFile, 'utf8').trim().split('\n');
  assert.equal(
    log2.filter(l => l.startsWith('cli:__graph schema')).length,
    0,
    `expected 0 pinned schema spawns on warm contract cache, got: ${log2.join(', ')}`
  );
});

test('T5 lsp.ts guard: lsp.level === "syntax" never confirms edges and never triggers SYSTEMIC halt on indexing or syntax fallback', () => {
  const root = realpathSync(tempDir('t14-t5-syntax-'));
  const fakeCli = join(root, 'fake-lsp.mjs');
  writeFileSync(
    fakeCli,
    `const [tool, , json] = process.argv.slice(2);
if (tool === 'config') { console.log(JSON.stringify({ key: 'WORKSPACE_ROOT', value: null })); process.exit(0); }
const input = JSON.parse(json ?? '{}');
const mode = process.env.SYNTAX_MODE;
const target = ${JSON.stringify(join(root, 'target.ts'))};
const data = mode === 'indexing-syntax'
  ? {
      lsp: { level: 'syntax', fellBackFrom: { level: 'server', reason: 'languageServerIndexing' } },
      isPartial: true,
      partialReasons: ['languageServerIndexing'],
      files: [{ path: target, matches: [{ symbolName: 'target', line: 1, sites: [{ line: 2 }] }] }],
    }
  : mode === 'bare-syntax'
    ? {
        // Even if isPartial were omitted, explicit lsp.level === "syntax" must NEVER confirm edges.
        lsp: { level: 'syntax' },
        files: [{ path: target, matches: [{ symbolName: 'target', line: 1, sites: [{ line: 2 }] }] }],
      }
    : {
        // IDE bridge answers confirm edges in-run but must NOT be stored under CLI server cache keys.
        lsp: { level: 'ide' },
        files: [{ path: target, matches: [{ symbolName: 'target', line: 1, sites: [{ line: 2 }] }] }],
      };
console.log(JSON.stringify({ results: input.queries.map((_, index) => ({ index, data })) }));
`
  );

  for (const mode of ['indexing-syntax', 'bare-syntax', 'ide']) {
    const script = `
      import assert from 'node:assert/strict';
      import { lspPhase } from ${JSON.stringify(lspUrl)};
      const stored = [];
      const cache = {
        lookup: async () => new Map(),
        store: (p, c) => stored.push({ id: p.id, count: c.length }),
        flush: async () => {},
      };
      const D = {
        files: [{ id: 'source.ts', language: 'typescript' }, { id: 'target.ts', language: 'typescript' }],
        symbols: [
          { id: 'source.ts#first', file: 'source.ts', name: 'first', kind: 'function', line: 1, endLine: 3 },
          { id: 'source.ts#second', file: 'source.ts', name: 'second', kind: 'function', line: 4, endLine: 6 },
          { id: 'target.ts#target', file: 'target.ts', name: 'target', kind: 'function', line: 1, endLine: 3 },
        ],
        calls: [],
        hubFiles: ['source.ts'],
        coverage: {},
        snapshot: { isPartial: false },
      };
      const res = await lspPhase(D, { root: ${JSON.stringify(root)}, emit: () => {}, jobs: 2, batchSize: 1, cache });
      console.log(JSON.stringify({ calls: D.calls.length, resolved: res.resolved, probed: res.probed, stopped: res.stopped, unanswered: res.unanswered, stored }));
    `;
    const r = spawnSync(process.execPath, ['--input-type=module', '-e', script], {
      encoding: 'utf8',
      env: {
        ...process.env,
        OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
        SYNTAX_MODE: mode,
      },
    });
    assert.equal(r.status, 0, r.stderr);
    const out = JSON.parse(r.stdout);
    if (mode === 'ide') {
      assert.equal(out.resolved, 2, 'IDE level still confirms edges in-run');
      assert.equal(out.calls, 2);
      assert.deepEqual(out.stored, [], 'G-BUG-6: IDE answers are never cached under CLI server route keys');
    } else {
      assert.equal(out.resolved, 0, `${mode}: syntax fallback never confirms semantic edges`);
      assert.equal(out.calls, 0, `${mode}: no LSP edges added from syntax fallback`);
      assert.equal(out.probed, 2, `${mode}: both batches probed (no SYSTEMIC halt on batch 1)`);
      assert.deepEqual(out.stopped, [], `${mode}: stopped must be empty`);
      assert.deepEqual(out.stored, [], `${mode}: never cached`);
    }
  }
});

test('G-BUG-4 & G-BUG-6: restore(snap) rebinds UTC-timestamped snapshots across reverts/clones; OCTOCODE_LSP_ROUTER isolates LSP cache without invalidating AST chunks', () => {
  const base = realpathSync(tempDir('t14-gbug4-6-'));
  const home = join(base, 'home');
  const clone1 = join(base, 'clone1');
  const clone2 = join(base, 'clone2');
  for (const dir of [clone1, clone2]) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'a.ts'), 'export function a() { return 1; }\n');
  }
  const fakeCli = join(base, 'cli.cjs');
  writeFileSync(
    fakeCli,
    `#!/usr/bin/env node
${fakeCatalog}
const a = process.argv.slice(2);
if (a[0] === 'schema') console.log(JSON.stringify({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } }));
else if (a[0] === 'lsp-server') console.log(JSON.stringify({ routes: [{ extension: '.ts', available: true, server: { command: process.execPath, args: ['--stdio'], source: 'bundled', languageId: 'typescript' } }] }));
`,
    { mode: 0o755 }
  );

  const script = join(base, 'probe.mjs');
  writeFileSync(
    script,
    `import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { RunCache } from ${JSON.stringify(cacheUrl)};

const home = ${JSON.stringify(home)};
const clone1 = ${JSON.stringify(clone1)};
const clone2 = ${JSON.stringify(clone2)};
const baseReq = dir => ({
  id: 'root',
  section: dir,
  sectionDir: dir,
  files: ['a.ts'],
  exclude: [],
  file: null,
  cross: false,
  extensions: new Set(['ts']),
});

// 1. G-BUG-6: OCTOCODE_LSP_ROUTER must NOT change ChunkParts key, MUST change LspGroupParts key.
process.env.OCTOCODE_LSP_ROUTER = 'adaptive';
const c1 = new RunCache({ enabled: true }, () => {}, home);
const p1 = await c1.chunk(baseReq(clone1));
const out1 = join(${JSON.stringify(base)}, 'out1');
mkdirSync(join(out1, 'evidence'), { recursive: true });
const snap1 = { graph: '20261222T120000Z-clone1-111111', root: clone1, counts: { nodes: 1, edges: 0 } };
const sectionData1 = {
  section: clone1,
  evidence: 'evidence',
  coverage: { isPartial: false, partialReasons: [], files: 1, isolated: 1, imports: 0, calls: 0, callsOutside: 0, outsideRoot: 0, declarations: 1, symbolsInCalls: 0 },
  frozen: false,
  ms: { ingest: 1, total: 2 },
  snapshot: { id: snap1.graph, root: clone1, queryRoot: clone1, counts: snap1.counts, isPartial: false },
  files: [{ id: 'a.ts', label: 'a.ts', group: '.', language: 'typescript', roles: [], fanIn: 0, fanOut: 0 }],
  imports: [],
  symbols: [],
  calls: [],
  fnFiles: [],
  insights: { hubs: [], health: {}, findings: {}, issues: [], cycles: { all: [], total: 0, runtime: 0, largestRuntime: 0, top: [] }, groups: [], mutualGroups: [] },
  externals: [],
  outsideRoot: [],
  declarations: [{ id: 'a.ts#a', file: 'a.ts', name: 'a', kind: 'function', line: 1, exported: true }],
  unresolvedCalls: [],
  uses: [],
};
writeFileSync(join(out1, 'data.json.gz'), gzipSync(JSON.stringify(sectionData1)));
writeFileSync(join(out1, 'evidence', 'ingest.json.gz'), gzipSync(JSON.stringify(snap1)));
await p1.store(out1, sectionData1);

// Store one LSP answer under OCTOCODE_LSP_ROUTER=adaptive.
const lspCtx = { declarations: sectionData1.declarations, options: { exclude: [] }, imports: [] };
const probes1 = await c1.probes(clone1, lspCtx);
const decl = { id: 'a.ts#a', file: 'a.ts', name: 'a', line: 1, kind: 'function' };
assert.equal((await probes1.lookup([decl])).size, 0);
probes1.store(decl, []);
await probes1.flush();

// Switch OCTOCODE_LSP_ROUTER=legacy: AST chunk MUST HIT; LSP cache MUST MISS with part: 'settings'.
process.env.OCTOCODE_LSP_ROUTER = 'legacy';
const c2 = new RunCache({ enabled: true }, () => {}, home);
const p2 = await c2.chunk(baseReq(clone1));
assert.equal(p2.key, p1.key, 'G-BUG-6: OCTOCODE_LSP_ROUTER must not alter AST ChunkParts key');
assert.equal(p2.hit, true);

// 2. G-BUG-4: restore(snap) accepts new UTC timestamp on revert in same dir AND across clone2!
const outRevert = join(${JSON.stringify(base)}, 'out-revert');
const snapRevert = { graph: '20261222T120500Z-clone1-111111', root: clone1, counts: { nodes: 1, edges: 0 } };
const restoredRevert = await p2.restore(outRevert, snapRevert);
assert.ok(restoredRevert, 'G-BUG-4: revert with new UTC timestamp restores cleanly');
assert.equal(restoredRevert.snapshot.id, snapRevert.graph, 'restored snapshot.id is rebound to fresh snapshot');

// The six-hex-digit root tag can be all decimal. Only the sequence may change.
for (const seq of ['2', '10', '100']) {
  const graph = snapRevert.graph + '-' + seq;
  const restored = await p2.restore(outRevert, { ...snapRevert, graph });
  assert.equal(restored?.snapshot.id, graph, 'same scope with a collision sequence');
}
for (const suffix of ['222222', '222222-2', '111111-other', '111111-2-3']) {
  const graph = '20261222T120501Z-clone1-' + suffix;
  assert.equal(await p2.restore(outRevert, { ...snapRevert, graph }), null, graph);
}

const pClone = await c2.chunk(baseReq(clone2));
assert.equal(pClone.hit, true, 'G-BUG-4: content-identical clone2 hits chunk cache');
const outClone = join(${JSON.stringify(base)}, 'out-clone');
const snapClone = { graph: '20261222T120900Z-clone2-222222', root: clone2, counts: { nodes: 1, edges: 0 } };
const restoredClone = await pClone.restore(outClone, snapClone);
assert.ok(restoredClone, 'G-BUG-4: clone2 with different slug/timestamp restores cleanly');
assert.equal(restoredClone.snapshot.id, snapClone.graph);
assert.equal(restoredClone.section, clone2);

const probes2 = await c2.probes(clone1, lspCtx);
assert.equal((await probes2.lookup([decl])).size, 0, 'G-BUG-6: changing OCTOCODE_LSP_ROUTER misses LSP cache');
await probes2.flush();
const lspEv = c2.events.find(e => e.scope === 'lsp');
assert.equal(lspEv.reason.part, 'settings', 'G-BUG-6: LSP miss names settings');
`
  );
  const run = spawnSync(process.execPath, [script], {
    encoding: 'utf8',
    env: {
      ...process.env,
      OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
      OCTOCODE_HOME: home,
      WORKSPACE_ROOT: clone1,
    },
  });
  assert.equal(run.status, 0, run.stderr || run.stdout);
});

test('G-BUG-5: AsyncLocalStorage fiber-scoped out-lock allows same-fiber re-entrancy and serializes sibling fibers in the same PID', async () => {
  const dir = realpathSync(tempDir('t14-gbug5-'));
  const order = [];
  let releaseFirst;
  const firstEntered = new Promise(resolve => {
    releaseFirst = resolve;
  });
  let finishFirst;
  const allowFirstExit = new Promise(resolve => {
    finishFirst = resolve;
  });

  const fiberA = withOutLock(dir, async () => {
    order.push('A:start');
    assert.equal(hasOutLock(dir), true);
    // Same-fiber re-entrancy succeeds for both async and sync lock helpers.
    await withOutLock(dir, () => {
      order.push('A:reenter-async');
    });
    withOutLockSync(dir, () => {
      order.push('A:reenter-sync');
    });
    releaseFirst();
    await allowFirstExit;
    order.push('A:end');
  });

  await firstEntered;
  // Sibling fiber in the same Node PID does NOT hold the lock.
  assert.equal(hasOutLock(dir), false);
  // A sibling fiber calling withOutLockSync must fail fast rather than silently bypassing the lock or deadlocking.
  assert.throws(
    () => withOutLockSync(dir, () => {}),
    /another async operation holds it/
  );
  // A sibling fiber calling withOutLock queues behind fiberA until fiberA finishes.
  const fiberB = withOutLock(dir, () => {
    order.push('B:run');
  });
  await new Promise(r => setTimeout(r, 20));
  assert.deepEqual(order, ['A:start', 'A:reenter-async', 'A:reenter-sync']);
  finishFirst();
  await Promise.all([fiberA, fiberB]);
  assert.deepEqual(order, [
    'A:start',
    'A:reenter-async',
    'A:reenter-sync',
    'A:end',
    'B:run',
  ]);
});

test('G-BUG-7: readGraphFile/editedSince/sourceChanges handle stitched.json -> data.json transition without ENOENT TOCTOU', () => {
  const dir = realpathSync(tempDir('t14-gbug7-toctou-'));
  const root = join(dir, 'repo');
  const out = join(dir, 'out');
  mkdirSync(root, { recursive: true });
  mkdirSync(out, { recursive: true });
  writeFileSync(join(root, 'a.ts'), 'export const a = 1;\n');
  const graph = {
    section: root,
    files: [{ id: 'a.ts', kind: 'file', language: 'typescript' }],
    symbols: [],
    imports: [],
    calls: [],
  };
  writeFileSync(join(out, 'data.json'), JSON.stringify(graph));
  // Simulate reader holding a stale path to stitched.json right after data.json replaced & removed it.
  const vanishedStitched = join(out, 'stitched.json');
  assert.equal(existsSync(vanishedStitched), false);
  const loaded = readGraphFile(vanishedStitched);
  assert.equal(loaded.files.length, 1);
  assert.deepEqual(editedSince(loaded, vanishedStitched), []);
  assert.deepEqual(sourceChanges(loaded, vanishedStitched).files, []);
});

test('G-BUG-7: staged refresh preserves existing chunks/ intact when rebuild aborts or fails mid-way', () => {
  const base = realpathSync(tempDir('t14-gbug7-stage-'));
  const root = join(base, 'repo');
  const out = join(base, 'out');
  const home = join(base, 'home');
  mkdirSync(root, { recursive: true });
  mkdirSync(join(out, 'chunks', 'root'), { recursive: true });
  writeFileSync(join(root, 'a.ts'), 'export function a() { return 1; }\n');

  const originalChunk = {
    section: root,
    frozen: false,
    snapshot: { id: 'snap-v1', root, queryRoot: root, isPartial: false },
    files: [{ id: 'a.ts', language: 'typescript', roles: [] }],
    imports: [],
    symbols: [],
    calls: [],
    fnFiles: [],
    insights: { hubs: [], health: {}, findings: {}, issues: [], cycles: { all: [], total: 0, runtime: 0, largestRuntime: 0, top: [] }, groups: [], mutualGroups: [] },
    externals: [],
    outsideRoot: [],
    declarations: [],
    unresolvedCalls: [],
    uses: [],
    coverage: { isPartial: false, partialReasons: [], files: 1, isolated: 1, imports: 0, calls: 0, callsOutside: 0, outsideRoot: 0, declarations: 0, symbolsInCalls: 0 },
  };
  const origBytes = gzipSync(JSON.stringify(originalChunk));
  writeFileSync(join(out, 'chunks', 'root', 'data.json.gz'), origBytes);
  writeFileSync(join(out, 'listing.json'), JSON.stringify(['a.ts']));
  writeFileSync(
    join(out, 'data.json'),
    JSON.stringify({
      section: root,
      files: [{ id: 'a.ts', chunk: 'root', language: 'typescript' }],
      imports: [],
      symbols: [],
      calls: [],
      chunks: [{ id: 'root', path: '.', files: 1, built: true }],
      coverage: { bindingScope: 'repository' },
      snapshot: { isPartial: false },
    })
  );
  writeFileSync(
    join(out, 'events.jsonl'),
    `${JSON.stringify({ seq: 0, t: 0, type: 'run', root, out, options: { lsp: 'off', jobs: 2, ingestJobs: 1, whole: false, exclude: [] }, workspace: root })}\n`
  );

  // Edit a.ts and have graphBuild fail so refresh fails after starting rebuild.
  writeFileSync(join(root, 'a.ts'), 'export function a() { return 2; }\n');
  const fakeCli = join(base, 'cli.cjs');
  writeFileSync(
    fakeCli,
    `#!/usr/bin/env node
${fakeCatalog}
const a = process.argv.slice(2);
const input = JSON.parse(a.find(x => x.startsWith('{')) ?? '{}'), row = input.queries?.[0] ?? {};
if (a[0] === 'schema') console.log(JSON.stringify({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } }));
else if (a[0] === 'structureSearch') console.log(JSON.stringify({ results: [{ index: 0, data: { files: [{ [${JSON.stringify(`${root}/`)}]: ['a.ts'] }] } }] }));
else if (a[0] === 'graphBuild') { console.error('simulated mid-refresh build crash'); process.exit(2); }
else if (row.operation === 'stale') console.log(JSON.stringify({ results: [{ index: 0, data: { graph: { id: row.graph }, rows: [{ path: 'a.ts', status: 'changed' }], fresh: false, analysisCurrent: true } }] }));
`,
    { mode: 0o755 }
  );

  const script = join(base, 'run-refresh.mjs');
  writeFileSync(
    script,
    `import assert from 'node:assert/strict';
import { refreshRun } from ${JSON.stringify(refreshUrl)};
await assert.rejects(
  () => refreshRun({ root: ${JSON.stringify(root)}, out: ${JSON.stringify(out)}, opts: { lsp: 'off' }, emit: () => {}, cache: { enabled: false } }),
  /No chunk was built/
);
`
  );
  const run = spawnSync(process.execPath, [script], {
    encoding: 'utf8',
    env: {
      ...process.env,
      OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
      OCTOCODE_HOME: home,
      WORKSPACE_ROOT: root,
    },
  });
  assert.equal(run.status, 0, run.stderr || run.stdout);
  assert.deepEqual(
    readFileSync(join(out, 'chunks', 'root', 'data.json.gz')),
    origBytes,
    'original chunks/root/data.json.gz must remain untouched after failed refresh'
  );
  // No leftover .chunks-stage-* directories.
  const entries = readdirSync(out);
  assert.ok(
    !entries.some(name => name.startsWith('.chunks-stage-')),
    `expected no leftover staging dirs, got: ${entries.join(', ')}`
  );
});

test('G-BUG-2: aborted build with --lsp smart does not hang in finally waiting on warmLanguageServers', () => {
  const base = realpathSync(tempDir('t14-gbug2-warmup-'));
  const home = join(base, 'home');
  const root = join(base, 'repo');
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, 'package.json'), '{"name":"demo"}\n');
  writeFileSync(join(root, 'a.ts'), 'export function a() { return 1; }\n');
  const fakeCli = join(base, 'cli.cjs');
  writeFileSync(
    fakeCli,
    `#!/usr/bin/env node
const { createInterface } = require('node:readline');
const args = process.argv.slice(2);
if (args[0] === 'serve' && args[1] === '--stdio') {
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', line => {
    if (!line.trim()) return;
    const req = JSON.parse(line);
    if (req.cancel !== undefined) return;
    if (req.tool === 'structureSearch') {
      process.stdout.write(JSON.stringify({
        id: req.id,
        exit: 0,
        stdout: JSON.stringify({ results: [{ index: 0, data: { files: [{ [req.input.queries[0].path + '/']: ['package.json', 'a.ts'] }] } }] }),
      }) + '\\n');
      return;
    }
    // Both lspSearch (warmup) and graphBuild intentionally hang until aborted.
  });
  return;
}
${fakeCatalog}
const postArgs = process.argv.slice(2);
if (postArgs[0] === 'schema') {
  console.log(JSON.stringify({ querySchema: { properties: { target: { anyOf: [{ type: 'string' }, { type: 'array', maxItems: 100 }] } } } }));
}
`,
    { mode: 0o755 }
  );
  const script = join(base, 'abort-run.mjs');
  writeFileSync(
    script,
    `import assert from 'node:assert/strict';
import { closeStdioWorker } from ${JSON.stringify(libUrl)};
import { defaults, runPipeline } from ${JSON.stringify(pipelineUrl)};
const ac = new AbortController();
let abortedAt = 0;
await assert.rejects(
  () => runPipeline({
    root: ${JSON.stringify(root)},
    out: ${JSON.stringify(join(base, 'out'))},
    opts: { ...defaults(), lsp: 'smart' },
    emit: ev => {
      if (ev.type === 'phase' && ev.id === 'graph' && ev.state === 'start' && !abortedAt) {
        setTimeout(() => {
          abortedAt = Date.now();
          ac.abort(new Error('user-aborted'));
        }, 50);
      }
    },
    signal: ac.signal,
  }),
  /user-aborted/
);
assert.ok(abortedAt > 0, 'abort fired after warmup and graph phase started');
assert.ok(Date.now() - abortedAt < 2000, 'aborted pipeline returned promptly without blocking on warmup');
await closeStdioWorker({ force: true });
`
  );
  const run = spawnSync(process.execPath, [script], {
    encoding: 'utf8',
    timeout: 15000,
    env: {
      ...process.env,
      OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
      OCTOCODE_GRAPH_STDIO: '1',
      OCTOCODE_HOME: home,
      WORKSPACE_ROOT: root,
    },
  });
  assert.equal(run.status, 0, run.stderr || run.stdout);
});

test('G-BUG-8: nativeWorkspaceRoot invalidates when WORKSPACE_ROOT or cwd changes', () => {
  const base = realpathSync(tempDir('t14-gbug8-memo-'));
  const dirA = join(base, 'a');
  const dirB = join(base, 'b');
  mkdirSync(dirA, { recursive: true });
  mkdirSync(dirB, { recursive: true });
  const fakeCli = join(base, 'cli.cjs');
  writeFileSync(fakeCli, `#!/usr/bin/env node\n${fakeCatalog}\n`, { mode: 0o755 });
  const script = join(base, 'check-memo.mjs');
  writeFileSync(
    script,
    `import assert from 'node:assert/strict';
import { nativeWorkspaceRoot } from ${JSON.stringify(libUrl)};
process.env.WORKSPACE_ROOT = ${JSON.stringify(dirA)};
assert.equal(await nativeWorkspaceRoot(), ${JSON.stringify(dirA)});
process.env.WORKSPACE_ROOT = ${JSON.stringify(dirB)};
assert.equal(await nativeWorkspaceRoot(), ${JSON.stringify(dirB)});
`
  );
  const run = spawnSync(process.execPath, [script], {
    encoding: 'utf8',
    env: {
      ...process.env,
      OCTOCODE_CLI: `${process.execPath} ${fakeCli}`,
      OCTOCODE_HOME: join(base, 'home'),
    },
  });
  assert.equal(run.status, 0, run.stderr || run.stdout);
});

test('G-BUG-5 & G-BUG-8 static invariants: serve.ts /refresh uses withOutLock, wiki/links-proposed use fiber-scoped locks, mcp-server.ts deduplicates concurrent openGraph', () => {
  const serveSrc = readFileSync(
    new URL('../src/runtime/serve.ts', import.meta.url),
    'utf8'
  );
  assert.match(serveSrc, /withOutLock\(ctx\.out,\s*async\s*\(\)\s*=>\s*\{\s*await\s+refreshRun\(/);

  const wikiSrc = readFileSync(
    new URL('../src/runtime/wiki.ts', import.meta.url),
    'utf8'
  );
  assert.doesNotMatch(wikiSrc, /isLockedByThisProcess/);

  const linksSrc = readFileSync(
    new URL('../src/runtime/links-proposed.ts', import.meta.url),
    'utf8'
  );
  assert.doesNotMatch(linksSrc, /isLockedByThisProcess/);

  const mcpSrc = readFileSync(
    new URL('../src/runtime/mcp-server.ts', import.meta.url),
    'utf8'
  );
  assert.match(mcpSrc, /const\s+openingViewers\s*=\s*new\s+Map/);
  assert.match(mcpSrc, /const\s+inFlightOpen\s*=\s*openingViewers\.get\(buildKey\)/);
});
