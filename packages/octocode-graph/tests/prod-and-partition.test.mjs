import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { PassThrough } from 'node:stream';
import { planBuild, selectedScopes } from '../src/runtime/build-plan.ts';
import {
  PROD_EXCLUDES,
  chunkMaxDepth,
  depthExcludeGlob,
  effectiveExcludes,
  isDirExcluded,
  matchesExclude,
  pathDepth,
  sectionExcludes,
} from '../src/runtime/exclude.ts';
import {
  parseCargoManifest,
  readPackageName,
} from '../src/runtime/manifests.ts';
import {
  createBuildProgressBridge,
  extractProgressToken,
} from '../src/runtime/mcp-progress.ts';
import { serve } from '../src/runtime/mcp-server.ts';
import { buildGraph, openGraph, refreshGraph } from '../src/runtime/api.ts';
import { formatResult, runQuery } from '../src/runtime/query-api.ts';
import { runOptions } from '../src/runtime/lib/run-options.ts';
import { stitchPhase } from '../src/runtime/pipeline.ts';
import { tempDir } from './test-tmp.mjs';

test('PROD_EXCLUDES matches test/bench/fixture paths and leaves production files untouched', () => {
  const excluded = [
    'crates/runtime/tests/architecture_guards.rs',
    'crates/runtime/src/runtime/tests.rs',
    'crates/runtime/src/runtime/error_tests.rs',
    'crates/runtime/src/foo_test.rs',
    'crates/tool-graph/src/ast_graph/store/query/window_tests/budget.rs',
    'crates/runtime/benches/output_stages.rs',
    'packages/app/src/worker.test.ts',
    'packages/app/src/worker.spec.tsx',
    'packages/app/__tests__/index.js',
    'pkg/server/handler_test.go',
    'python/tests/test_api.py',
    'python/src/api_test.py',
    'java/src/RouterTest.java',
    'cpp/parser_test.cpp',
    'fixtures/sample.json',
  ];
  for (const path of excluded) {
    assert.equal(
      matchesExclude(path, PROD_EXCLUDES),
      true,
      `expected --prod to exclude ${path}`
    );
  }
  const production = [
    'crates/runtime/src/runtime/engine.rs',
    'crates/tools-shared/src/test_code.rs',
    'crates/runtime/src/attestation.rs',
    'crates/runtime/src/latest.rs',
    'packages/app/src/contest.ts',
    'packages/app/src/inspector.ts',
    'python/src/protest.py',
    'go/src/attest.go',
    'Cargo.toml',
  ];
  for (const path of production) {
    assert.equal(
      matchesExclude(path, PROD_EXCLUDES),
      false,
      `expected --prod to keep production file ${path}`
    );
  }
});

test('matchesExclude supports directory names, filename globs, and slash-scoped globs', () => {
  assert.equal(
    matchesExclude('crates/a/src/foo_tests.rs', ['*_tests.rs']),
    true
  );
  assert.equal(matchesExclude('crates/a/tests/bar.rs', ['**/tests/**']), true);
  assert.equal(
    matchesExclude('crates/a/src/gen/x.rs', ['crates/a/src/gen']),
    true
  );
  assert.equal(
    matchesExclude('crates/b/src/gen/x.rs', ['crates/a/src/gen']),
    false
  );
  assert.equal(isDirExcluded('crates/a/tests', PROD_EXCLUDES), true);
  assert.equal(isDirExcluded('crates/a/src', PROD_EXCLUDES), false);
  assert.ok(
    effectiveExcludes({ exclude: ['vendor'], prod: true }).includes('vendor')
  );
  assert.ok(
    effectiveExcludes({ exclude: ['vendor'], prod: true }).includes('tests')
  );
  assert.deepEqual(
    sectionExcludes('crates/a', [
      'tests',
      'crates/a/src/gen',
      'crates/b/src/gen',
      'crates/**/a/generated',
    ]),
    ['tests', 'src/gen', 'generated', '**/a/generated']
  );
  assert.deepEqual(sectionExcludes('crates/a/sub', ['crates/a']), ['**']);
});

test('Cargo workspaces build one whole snapshot by default regardless of size and split only on --partitioned', () => {
  const makeCargoFiles = perCrate => {
    const out = ['Cargo.toml', 'crates/a/Cargo.toml', 'crates/b/Cargo.toml'];
    for (let i = 0; i < perCrate; i++) {
      out.push(`crates/a/src/f${i}.rs`);
      out.push(`crates/b/src/f${i}.rs`);
    }
    return out;
  };
  const extensions = new Set(['rs']);

  // Small Cargo workspace stays one repository snapshot with per-crate export partitions.
  const smallFiles = makeCargoFiles(5);
  const small = planBuild(smallFiles, { extensions });
  assert.equal(small.snapshots.length, 1);
  assert.equal(small.snapshots[0].path, '.');
  assert.equal(small.partitions.length, 2);
  assert.equal(small.partitionedByPlan, false);

  // Large Cargo workspace (2,500 files) also stays one repository snapshot by default.
  const largeFiles = makeCargoFiles(1250);
  const large = planBuild(largeFiles, { extensions });
  assert.equal(large.snapshots.length, 1);
  assert.equal(large.snapshots[0].path, '.');
  assert.equal(large.partitions.length, 2);
  assert.equal(large.partitionedByPlan, false);

  // Explicit partitioned: true splits package partitions into parallel snapshots.
  const explicit = planBuild(largeFiles, { extensions, partitioned: true });
  assert.equal(explicit.snapshots.length, 2);
  assert.equal(explicit.partitionedByPlan, true);
  assert.deepEqual(explicit.snapshots.map(s => s.path).toSorted(), [
    'crates/a',
    'crates/b',
  ]);

  // --whole merges export partitions into one group as well.
  const whole = planBuild(largeFiles, { extensions, whole: true });
  assert.equal(whole.snapshots.length, 1);
  assert.equal(whole.partitions.length, 1);
  assert.equal(whole.partitionedByPlan, false);
});

test('runOptions parses --prod and --partitioned and rejects --partitioned with --whole', () => {
  const dir = tempDir('run-options-flags-');
  mkdirSync(join(dir, 'src'), { recursive: true });
  const parsed = runOptions([dir, '--prod', '--partitioned', '--lsp', 'off']);
  assert.equal(parsed.opts.prod, true);
  assert.equal(parsed.opts.partitioned, true);
  assert.equal(parsed.opts.lsp, 'off');
  assert.throws(
    () => runOptions([dir, '--partitioned', '--whole']),
    /--partitioned cannot be combined with --whole/
  );
  assert.throws(
    () =>
      selectedScopes(dir, {
        lsp: 'off',
        whole: true,
        partitioned: true,
        exclude: [],
        jobs: 1,
        ingestJobs: 1,
      }),
    /--partitioned cannot be combined with --whole/
  );
});

test('stitchPhase discloses testsExcluded for --prod and partitioned note for parallel package snapshots', () => {
  const root = tempDir('prod-partition-stitch-');
  const part = () => ({
    files: [],
    imports: [],
    symbols: [],
    calls: [],
    externals: [],
    insights: { health: {}, findings: {}, issues: [], cycles: { all: [] } },
  });
  const chunks = [
    { id: 'crates-a', path: 'crates/a', files: 1 },
    { id: 'crates-b', path: 'crates/b', files: 1 },
  ];
  const D = stitchPhase({
    root,
    chunks,
    partitions: chunks,
    partitionedByPlan: true,
    datas: new Map(chunks.map(c => [c.id, part()])),
    files: [],
    emit() {},
    opts: {
      jobs: 1,
      ingestJobs: 1,
      lsp: 'off',
      whole: false,
      prod: true,
      partitioned: true,
      exclude: [],
    },
  });
  assert.equal(D.coverage.bindingScope, 'partitioned');
  assert.equal(D.coverage.prod, true);
  assert.equal(D.coverage.isPartial, true);
  assert.ok(D.coverage.partialReasons.includes('bindingScopePartitioned'));
  assert.ok(D.coverage.partialReasons.includes('testsExcluded'));
  assert.match(D.coverage.note, /parallel snapshots/);
  assert.match(D.coverage.note, /--prod/);
});

test('pathDepth, depthExcludeGlob, chunkMaxDepth, and --max-depth validation agree', () => {
  assert.equal(pathDepth('.'), 0);
  assert.equal(pathDepth('root.ts'), 1);
  assert.equal(pathDepth('a/b.ts'), 2);
  assert.equal(pathDepth('a/b/c.ts'), 3);

  assert.equal(depthExcludeGlob(1), '*/**');
  assert.equal(depthExcludeGlob(2), '*/*/**');
  assert.equal(depthExcludeGlob(3), '*/*/*/**');
  assert.equal(matchesExclude('root.ts', [depthExcludeGlob(1)]), false);
  assert.equal(matchesExclude('a/b.ts', [depthExcludeGlob(1)]), true);
  assert.equal(matchesExclude('a/b.ts', [depthExcludeGlob(2)]), false);
  assert.equal(matchesExclude('a/b/c.ts', [depthExcludeGlob(2)]), true);

  assert.equal(chunkMaxDepth('.', 3), 3);
  assert.equal(chunkMaxDepth('crates/a', 3), 1);
  assert.equal(chunkMaxDepth('crates/a/sub', 3), 0);
  assert.equal(chunkMaxDepth('crates/a', undefined), undefined);

  const dir = tempDir('max-depth-opts-');
  mkdirSync(join(dir, 'a', 'b'), { recursive: true });
  const parsed = runOptions([dir, '--max-depth', '2', '--lsp', 'off']);
  assert.equal(parsed.opts.maxDepth, 2);
  assert.throws(
    () =>
      selectedScopes(dir, {
        lsp: 'off',
        whole: false,
        exclude: [],
        jobs: 1,
        ingestJobs: 1,
        maxDepth: 0,
      }),
    /--max-depth requires a positive integer/
  );
  assert.throws(
    () =>
      selectedScopes(dir, {
        lsp: 'off',
        whole: false,
        exclude: [],
        jobs: 1,
        ingestJobs: 1,
        scopes: ['a/b'],
        maxDepth: 2,
      }),
    /leaves no files under --max-depth 2/
  );
});

test('runQuery surfaces maxDepth, prod, and bindingScope on QueryScope and text output', () => {
  const root = tempDir('query-scope-fields-');
  const D = stitchPhase({
    root,
    chunks: [{ id: 'root', path: '.', files: 1 }],
    partitions: [{ id: 'root', path: '.', files: 1 }],
    datas: new Map([
      [
        'root',
        {
          files: [
            {
              id: 'src/a.ts',
              label: 'a.ts',
              group: 'src',
              fanIn: 0,
              fanOut: 0,
            },
          ],
          imports: [],
          symbols: [],
          calls: [],
          externals: [],
          insights: {
            health: {},
            findings: {},
            issues: [],
            cycles: { all: [] },
          },
        },
      ],
    ]),
    files: ['src/a.ts'],
    emit() {},
    opts: {
      jobs: 1,
      ingestJobs: 1,
      lsp: 'off',
      whole: false,
      prod: true,
      maxDepth: 2,
      exclude: [],
    },
  });
  const res = runQuery(D, 'overview');
  assert.equal(res.ok, true);
  assert.equal(res.scope.maxDepth, 2);
  assert.equal(res.scope.prod, true);
  assert.equal(res.scope.bindingScope, 'repository');
  assert.equal(res.scope.isPartial, true);
  assert.ok(res.scope.partialReasons.includes('maxDepthLimited'));
  assert.ok(res.scope.partialReasons.includes('testsExcluded'));
  const text = formatResult(res);
  assert.match(text, /maxDepth 2/);
  assert.match(text, /--prod/);
});

test('createBuildProgressBridge emits monotonic 0..100 updates, throttles ticks, and halts on close', () => {
  assert.equal(extractProgressToken({ _meta: { progressToken: 'p1' } }), 'p1');
  assert.equal(extractProgressToken({ _meta: { progressToken: 42 } }), 42);
  assert.equal(
    extractProgressToken({ _meta: { progressToken: '' } }),
    undefined
  );
  assert.equal(extractProgressToken({}), undefined);

  let clock = 1000;
  const seen = [];
  const bridge = createBuildProgressBridge(u => seen.push(u), {
    throttleMs: 250,
    now: () => clock,
  });
  bridge.onEvent({ type: 'run', name: 'demo' });
  bridge.onEvent({ type: 'phase', id: 'list', state: 'start' });
  bridge.onEvent({ type: 'phase', id: 'list', state: 'done', files: 10 });
  bridge.onEvent({ type: 'phase', id: 'graph', state: 'start', total: 2 });
  // Rapid throttled build lines at same progress level should coalesce within 250ms.
  bridge.onEvent({
    type: 'chunk',
    id: 'a',
    state: 'ingesting',
    build: 'parse 1',
  });
  clock += 50;
  bridge.onEvent({
    type: 'chunk',
    id: 'a',
    state: 'ingesting',
    build: 'parse 2',
  });
  clock += 300;
  bridge.onEvent({
    type: 'chunk',
    id: 'a',
    state: 'ingesting',
    build: 'parse 3',
  });
  bridge.onEvent({ type: 'progress', phase: 'graph', done: 1, total: 2 });
  bridge.onEvent({ type: 'progress', phase: 'graph', done: 2, total: 2 });
  bridge.onEvent({ type: 'done' });
  bridge.close();
  bridge.onEvent({ type: 'phase', id: 'verify', state: 'done' });

  assert.ok(seen.length >= 7);
  assert.equal(seen[0].progress, 2);
  assert.equal(seen.at(-1).progress, 100);
  assert.equal(seen.at(-1).total, 100);
  for (let i = 1; i < seen.length; i++) {
    assert.ok(
      seen[i].progress >= seen[i - 1].progress,
      `progress went backwards: ${seen[i - 1].progress} -> ${seen[i].progress}`
    );
  }
  assert.equal(
    seen.filter(u => u.message?.includes('parse 2')).length,
    0,
    'throttled sub-tick should be skipped'
  );
  assert.equal(
    seen.filter(u => u.message?.includes('parse 3')).length,
    1,
    'sub-tick after throttle window should emit'
  );

  // --lsp off spans graph..stitch smoothly up to 90 without a 78 -> 91 jump.
  const noLspSeen = [];
  const noLspBridge = createBuildProgressBridge(u => noLspSeen.push(u));
  noLspBridge.onEvent({ type: 'run', name: 'demo', options: { lsp: 'off' } });
  noLspBridge.onEvent({ type: 'progress', phase: 'graph', done: 2, total: 2 });
  noLspBridge.onEvent({ type: 'phase', id: 'stitch', state: 'done' });
  noLspBridge.onEvent({
    type: 'phase',
    id: 'lsp',
    state: 'done',
    note: '--lsp off',
  });
  noLspBridge.onEvent({ type: 'phase', id: 'verify', state: 'start' });
  assert.deepEqual(
    noLspSeen.map(u => u.progress),
    [2, 82, 90, 91]
  );
});

test('depth-bounded build prunes deeper files, isolates cache and query <root>, and preserves maxDepth on refresh', async () => {
  const dir = tempDir('depth-e2e-');
  const repo = join(dir, 'repo');
  const outDepth = join(dir, 'out-d2');
  const outFull = join(dir, 'out-full');
  mkdirSync(join(repo, 'src', 'deep', 'nested'), { recursive: true });
  writeFileSync(join(repo, 'index.ts'), 'export const root = 1;\n');
  writeFileSync(join(repo, 'src', 'mid.ts'), 'export const mid = 2;\n');
  writeFileSync(join(repo, 'src', 'deep', 'd3.ts'), 'export const d3 = 3;\n');
  writeFileSync(
    join(repo, 'src', 'deep', 'nested', 'd4.ts'),
    'export const d4 = 4;\n'
  );

  const depthSummary = await buildGraph(repo, {
    out: outDepth,
    maxDepth: 2,
    lsp: 'off',
  });
  assert.equal(depthSummary.maxDepth, 2);
  assert.equal(depthSummary.files, 2);
  const depthGraph = openGraph(outDepth);
  assert.deepEqual(depthGraph.data.files.map(f => f.id).toSorted(), [
    'index.ts',
    'src/mid.ts',
  ]);
  const q = depthGraph.query('overview');
  assert.equal(q.scope.maxDepth, 2);
  assert.equal(q.scope.isPartial, true);
  assert.ok(q.scope.partialReasons.includes('maxDepthLimited'));

  // Depth-limited build must not register as default for query <repo>.
  assert.throws(() => openGraph(repo), /no saved graph/);

  // Full build sharing cache must not collide with depth-limited chunk cache entry.
  const fullSummary = await buildGraph(repo, { out: outFull, lsp: 'off' });
  assert.equal(fullSummary.maxDepth, undefined);
  assert.equal(fullSummary.files, 4);

  // Refreshing the depth-limited result preserves maxDepth: 2 even after a deeper file changes.
  writeFileSync(join(repo, 'src', 'deep', 'd3.ts'), 'export const d3 = 33;\n');
  writeFileSync(join(repo, 'src', 'mid.ts'), 'export const mid = 22;\n');
  await refreshGraph(outDepth, { lsp: 'off' });
  const refreshed = openGraph(outDepth);
  assert.equal(refreshed.data.coverage.maxDepth, 2);
  assert.deepEqual(refreshed.data.files.map(f => f.id).toSorted(), [
    'index.ts',
    'src/mid.ts',
  ]);
});

test('MCP build_graph and refresh_graph stream notifications/progress only when _meta.progressToken is supplied', async () => {
  const dir = tempDir('mcp-progress-');
  const repo = join(dir, 'repo');
  mkdirSync(join(repo, 'src'), { recursive: true });
  writeFileSync(
    join(repo, 'src', 'a.ts'),
    'export function a() { return 1; }\n'
  );
  writeFileSync(
    join(repo, 'src', 'b.ts'),
    "import { a } from './a';\nexport function b() { return a(); }\n"
  );

  const input = new PassThrough();
  const output = new PassThrough();
  const messages = [];
  let buf = '';
  output.on('data', chunk => {
    buf += chunk.toString('utf8');
    let nl;
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl).trim();
      buf = buf.slice(nl + 1);
      if (line) messages.push(JSON.parse(line));
    }
  });

  const serverDone = serve('mcp', {
    input,
    output,
    handleSignals: false,
    exitOnClose: false,
  });

  const rpc = (id, method, params) =>
    new Promise(resolveMsg => {
      const check = () => {
        const hit = messages.find(m => m.id === id);
        if (hit) resolveMsg(hit);
        else setTimeout(check, 10);
      };
      input.write(
        `${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`
      );
      check();
    });

  await rpc(1, 'initialize', { protocolVersion: '2025-03-26' });

  // 1) build_graph WITH _meta.progressToken
  const buildWithToken = await rpc(2, 'tools/call', {
    name: 'build_graph',
    arguments: { path: repo, lsp: 'off', maxDepth: 2 },
    _meta: { progressToken: 'tok-build-1' },
  });
  assert.equal(buildWithToken.result.isError, undefined);
  assert.equal(buildWithToken.result.structuredContent.maxDepth, 2);
  const buildProgress = messages.filter(
    m =>
      m.method === 'notifications/progress' &&
      m.params?.progressToken === 'tok-build-1'
  );
  assert.ok(
    buildProgress.length >= 3,
    `expected >=3 progress notifications, got ${buildProgress.length}`
  );
  assert.equal(buildProgress.at(-1).params.progress, 100);
  assert.equal(buildProgress.at(-1).params.total, 100);
  for (let i = 1; i < buildProgress.length; i++) {
    assert.ok(
      buildProgress[i].params.progress >= buildProgress[i - 1].params.progress
    );
  }

  // 2) refresh_graph WITH _meta.progressToken
  writeFileSync(
    join(repo, 'src', 'a.ts'),
    'export function a() { return 2; }\n'
  );
  const outDir = buildWithToken.result.structuredContent.result;
  const refreshWithToken = await rpc(3, 'tools/call', {
    name: 'refresh_graph',
    arguments: { result: outDir },
    _meta: { progressToken: 99 },
  });
  assert.equal(refreshWithToken.result.isError, undefined);
  const refreshProgress = messages.filter(
    m => m.method === 'notifications/progress' && m.params?.progressToken === 99
  );
  assert.ok(
    refreshProgress.length >= 1,
    `expected >=1 refresh progress notification, got ${refreshProgress.length}`
  );
  assert.equal(refreshProgress.at(-1).params.progress, 100);

  // 3) build_graph WITHOUT _meta.progressToken must emit ZERO new progress notifications
  const beforeNoToken = messages.filter(
    m => m.method === 'notifications/progress'
  ).length;
  const buildNoToken = await rpc(4, 'tools/call', {
    name: 'build_graph',
    arguments: { path: repo, lsp: 'off' },
  });
  assert.equal(buildNoToken.result.isError, undefined);
  const afterNoToken = messages.filter(
    m => m.method === 'notifications/progress'
  ).length;
  assert.equal(afterNoToken, beforeNoToken);

  input.end();
  await serverDone;
});

test('parseCargoManifest and readPackageName read [package] and [lib] tables without raw-file regex drift', () => {
  const dir = tempDir('manifests-toml-');
  const cargo = [
    '[dependencies]',
    'name = "not-the-package" # decoy before [package]',
    '',
    '[package]',
    'name = "real-crate" # inline comment',
    'version = "0.1.0"',
    '',
    '[lib]',
    'name = "real_crate_lib"',
    'path = "src/custom.rs"',
  ].join('\n');
  writeFileSync(join(dir, 'Cargo.toml'), cargo);
  assert.deepEqual(parseCargoManifest(cargo), {
    packageName: 'real-crate',
    libName: 'real_crate_lib',
    libPath: 'src/custom.rs',
  });
  assert.equal(readPackageName(dir, '.'), 'real-crate');
});

test('PROD_EXCLUDES stays in lockstep with native engine/src/text/test_paths.rs conventions', () => {
  const rustFile = resolve(
    import.meta.dirname,
    '../../octocode-native/crates/engine/src/text/test_paths.rs'
  );
  if (!existsSync(rustFile)) return;
  const src = readFileSync(rustFile, 'utf8');
  const quoted = block => [...block.matchAll(/"([^"]+)"/g)].map(m => m[1]);
  const constBlock = name => {
    const m = src.match(
      new RegExp(`const ${name}:[^=]+=\\s*&\\[([\\s\\S]*?)\\];`)
    );
    assert.ok(m, `expected ${name} in test_paths.rs`);
    return m[1];
  };
  for (const dir of quoted(constBlock('TEST_DIRECTORIES'))) {
    assert.equal(
      matchesExclude(`pkg/${dir}/file.rs`, PROD_EXCLUDES),
      true,
      `PROD_EXCLUDES missed TEST_DIRECTORIES entry "${dir}"`
    );
  }
  for (const marker of quoted(constBlock('TEST_NAME_MARKERS'))) {
    assert.equal(
      matchesExclude(`pkg/src/foo${marker}ts`, PROD_EXCLUDES),
      true,
      `PROD_EXCLUDES missed TEST_NAME_MARKERS entry "${marker}"`
    );
  }
  for (const suffix of quoted(constBlock('TEST_STEM_SUFFIXES'))) {
    assert.equal(
      matchesExclude(`pkg/src/foo${suffix}.rs`, PROD_EXCLUDES),
      true,
      `PROD_EXCLUDES missed TEST_STEM_SUFFIXES file "${suffix}"`
    );
    assert.equal(
      matchesExclude(`pkg/src/foo${suffix}/bar.rs`, PROD_EXCLUDES),
      true,
      `PROD_EXCLUDES missed TEST_STEM_SUFFIXES dir "${suffix}"`
    );
  }
  for (const name of quoted(constBlock('TEST_FILE_NAMES'))) {
    assert.equal(
      matchesExclude(`pkg/src/${name}`, PROD_EXCLUDES),
      true,
      `PROD_EXCLUDES missed TEST_FILE_NAMES entry "${name}"`
    );
  }
  const prefixBlock = constBlock('TEST_STEM_PREFIXES');
  for (const [, exts, prefix] of prefixBlock.matchAll(
    /\(&\[([^\]]+)\],\s*"([^"]+)"\)/g
  )) {
    for (const ext of quoted(exts)) {
      assert.equal(
        matchesExclude(`pkg/src/${prefix}sample.${ext}`, PROD_EXCLUDES),
        true,
        `PROD_EXCLUDES missed TEST_STEM_PREFIXES "${prefix}*.${ext}"`
      );
    }
  }
  const classBlock = constBlock('TEST_CLASS_SUFFIXES');
  for (const [, exts, suffixes] of classBlock.matchAll(
    /\(&\[([^\]]+)\],\s*&\[([^\]]+)\]\)/g
  )) {
    for (const ext of quoted(exts)) {
      for (const suffix of quoted(suffixes)) {
        assert.equal(
          matchesExclude(`pkg/src/Foo${suffix}.${ext}`, PROD_EXCLUDES),
          true,
          `PROD_EXCLUDES missed TEST_CLASS_SUFFIXES "*${suffix}.${ext}"`
        );
      }
    }
  }
});
