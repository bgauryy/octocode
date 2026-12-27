// Regression & unit tests for Wave-2 Lane D (O1 cold-start & pinning, O11 JS pipeline hot-path optimizations).
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { basename, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';
import { eventLogWriter, withEventLog } from '../src/runtime/api.ts';
import {
  isImmutableInstalledBinary,
  resolveWorkspaceRootInProcess,
} from '../src/runtime/lib.ts';
import {
  executableDigest,
  freezeExecutable,
} from '../src/runtime/lib/pin-cli.ts';
import {
  createClosureMemo,
  installedClosure,
  measurePackages,
} from '../src/runtime/package-closure.ts';
import { evidenceWriter } from '../src/runtime/section.ts';
import { readResponse } from '../src/runtime/tools.ts';
import { tempDir } from './test-tmp.mjs';

const nativeBin = fileURLToPath(
  new URL(
    `../../octocode-native/npm/${process.platform}-${process.arch}/octocode-mcp${process.platform === 'win32' ? '.exe' : ''}`,
    import.meta.url
  )
);

test('O1-1a: freezeExecutable single-pass copy+hash handles multi-MiB files, stamp reuse, missing image recovery, private dir checks, and injected clock', async () => {
  const dir = realpathSync(tempDir('o1-pin-single-pass-'));
  const source = join(dir, 'octocode-mcp');
  const cache = join(dir, 'cache');
  // > 2 MiB payload spans multiple 1 MiB highWaterMark chunks.
  const payload = Buffer.alloc(2 * 1024 * 1024 + 137, 0x5a);
  payload.write('OCTO_HEADER', 0);
  payload.write('OCTO_TAIL', payload.length - 9);
  writeFileSync(source, payload, { mode: 0o755 });
  const expectedSha = createHash('sha256').update(payload).digest('hex');

  // Cold cache + injected alive: () => false must not prune its own active staging copy.
  const first = await freezeExecutable(source, cache, {
    now: Date.UTC(2026, 5, 1),
    alive: () => false,
  });
  assert.equal(basename(first), expectedSha);
  assert.equal(statSync(first).mode & 0o777, 0o500);
  assert.equal(Buffer.compare(readFileSync(first), payload), 0);

  // Warm stamp hit returns same image without re-copying.
  const second = await freezeExecutable(source, cache, {
    now: Date.UTC(2026, 5, 1, 1),
    alive: () => false,
  });
  assert.equal(second, first);

  // Stamp hit when image file was removed recreates the image in a single pass.
  rmSync(first, { force: true });
  assert.equal(existsSync(first), false);
  const recreated = await freezeExecutable(source, cache, {
    now: Date.UTC(2026, 5, 1, 2),
    alive: () => false,
  });
  assert.equal(recreated, first);
  assert.equal(Buffer.compare(readFileSync(recreated), payload), 0);

  // executableDigest hashes without copying into cache/pinned-cli/<sha256>.
  const directCache = join(dir, 'direct-cache');
  const directDigest = await executableDigest(source, directCache);
  assert.equal(directDigest, expectedSha);
  assert.equal(
    existsSync(join(directCache, expectedSha)),
    false,
    'executableDigest must not create a copied executable image'
  );
  assert.equal(
    readdirSync(join(directCache, 'digests')).length,
    1,
    'executableDigest persists its file-identity digest stamp'
  );

  // Non-private cache directory is refused by executableDigest (matching freezeExecutable).
  if (process.platform !== 'win32') {
    const publicCache = join(dir, 'public-cache');
    mkdirSync(publicCache, { mode: 0o755 });
    chmodSync(publicCache, 0o755);
    await assert.rejects(
      () => executableDigest(source, publicCache),
      /private directory/
    );
  }
});

test('O1-1a: immutable-binary gate allows node_modules/@octocodeai and OCTOCODE_HOME/native/<ver>, never workspace dev builds or symlinks to them', () => {
  const dir = realpathSync(tempDir('o1-immutable-gate-'));
  const octoHome = join(dir, 'octo-home');
  const devBin = join(dir, 'packages', 'octocode-native', 'npm', 'darwin-arm64', 'octocode-mcp');
  const installedBin = join(dir, 'node_modules', '@octocodeai', 'octocode-native-darwin-arm64', 'octocode-mcp');
  const symlinkedDevBin = join(dir, 'node_modules', '@octocodeai', 'octocode-native-symlink', 'octocode-mcp');
  const versionedBin = join(octoHome, 'native', '20.4.0', 'octocode-mcp');
  const flatNativeBin = join(octoHome, 'native', 'octocode-mcp');

  for (const file of [devBin, installedBin, versionedBin, flatNativeBin]) {
    mkdirSync(join(file, '..'), { recursive: true });
    writeFileSync(file, 'bin', { mode: 0o755 });
  }
  mkdirSync(join(symlinkedDevBin, '..'), { recursive: true });
  symlinkSync(devBin, symlinkedDevBin);

  const env = { OCTOCODE_HOME: octoHome };
  assert.equal(
    isImmutableInstalledBinary(installedBin, env),
    true,
    'installed node_modules/@octocodeai binary is immutable'
  );
  assert.equal(
    isImmutableInstalledBinary(versionedBin, env),
    true,
    'versioned <OCTOCODE_HOME>/native/<version>/<bin> is immutable'
  );
  assert.equal(
    isImmutableInstalledBinary(flatNativeBin, env),
    false,
    'unversioned <OCTOCODE_HOME>/native/<bin> is not immutable'
  );
  assert.equal(
    isImmutableInstalledBinary(devBin, env),
    false,
    'monorepo workspace dev build must always pin via freezeExecutable'
  );
  assert.equal(
    isImmutableInstalledBinary(symlinkedDevBin, env),
    false,
    'symlink inside node_modules/@octocodeai pointing to workspace dev build must still pin'
  );
  if (existsSync(nativeBin)) {
    assert.equal(
      isImmutableInstalledBinary(nativeBin, env),
      false,
      'repo packages/octocode-native/npm/<platform>/octocode-mcp must never bypass freezeExecutable'
    );
  }
});

test('O1-1b: resolveWorkspaceRootInProcess matches native config precedence, JSONC, relative OCTOCODE_HOME, and invalid-env shadow semantics', () => {
  const dir = realpathSync(tempDir('o1-ws-root-'));
  const fakeOsHome = join(dir, 'os-home');
  const octoHome = join(dir, 'octo-home');
  const cwd = join(dir, 'cwd');
  const fromEnv = join(dir, 'from-env');
  const fromHomeEnv = join(dir, 'from-home-env');
  const fromHomeRc = join(dir, 'from-home-rc');
  const fromWsEnv = join(dir, 'from-ws-env');
  const fromWsRc = join(dir, 'from-ws-rc');
  for (const d of [
    fakeOsHome,
    octoHome,
    join(cwd, '.octocode'),
    fromEnv,
    fromHomeEnv,
    fromHomeRc,
    fromWsEnv,
    fromWsRc,
    join(fakeOsHome, 'tilde-repo'),
  ]) {
    mkdirSync(d, { recursive: true });
  }

  // Workspace .env and .octocoderc MUST be ignored (WORKSPACE_ROOT is home-trusted).
  writeFileSync(
    join(cwd, '.octocode', '.env'),
    `WORKSPACE_ROOT=${fromWsEnv}\n`
  );
  writeFileSync(
    join(cwd, '.octocode', '.octocoderc'),
    JSON.stringify({ local: { workspaceRoot: fromWsRc } })
  );

  const baseEnv = {
    HOME: fakeOsHome,
    OCTOCODE_HOME: octoHome,
  };

  // 1. Default -> cwd (workspace files ignored).
  assert.equal(resolveWorkspaceRootInProcess(baseEnv, cwd), cwd);

  // 2. Home .octocoderc with JSONC (BOM, // comment, /* block */, trailing comma) + ~ expansion.
  writeFileSync(
    join(octoHome, '.octocoderc'),
    `\uFEFF// leading comment\n{\n  /* block comment */\n  "local": {\n    "workspaceRoot": "~/tilde-repo",\n  },\n}\n`
  );
  assert.equal(
    resolveWorkspaceRootInProcess(baseEnv, cwd),
    join(fakeOsHome, 'tilde-repo')
  );
  writeFileSync(
    join(octoHome, '.octocoderc'),
    JSON.stringify({ local: { workspaceRoot: fromHomeRc } })
  );
  assert.equal(resolveWorkspaceRootInProcess(baseEnv, cwd), fromHomeRc);

  // 3. Home .env beats home .octocoderc when process WORKSPACE_ROOT is unset or blank.
  writeFileSync(join(octoHome, '.env'), `WORKSPACE_ROOT=${fromHomeEnv}\n`);
  assert.equal(resolveWorkspaceRootInProcess(baseEnv, cwd), fromHomeEnv);
  assert.equal(
    resolveWorkspaceRootInProcess({ ...baseEnv, WORKSPACE_ROOT: '   ' }, cwd),
    fromHomeEnv
  );

  // 4. Process env beats home .env (including ~ expansion and trimming).
  assert.equal(
    resolveWorkspaceRootInProcess(
      { ...baseEnv, WORKSPACE_ROOT: `  ${fromEnv}  ` },
      cwd
    ),
    fromEnv
  );
  assert.equal(
    resolveWorkspaceRootInProcess(
      { ...baseEnv, WORKSPACE_ROOT: '~/tilde-repo' },
      cwd
    ),
    join(fakeOsHome, 'tilde-repo')
  );

  // 5. Invalid non-blank process WORKSPACE_ROOT shadows home .env and falls through directly to .octocoderc!
  assert.equal(
    resolveWorkspaceRootInProcess(
      { ...baseEnv, WORKSPACE_ROOT: 'relative/path' },
      cwd
    ),
    fromHomeRc
  );
  assert.equal(
    resolveWorkspaceRootInProcess(
      { ...baseEnv, WORKSPACE_ROOT: `${fromEnv}/../escape` },
      cwd
    ),
    fromHomeRc
  );

  // When .octocoderc is absent, invalid non-blank process WORKSPACE_ROOT falls through to cwd (skipping home .env).
  rmSync(join(octoHome, '.octocoderc'));
  assert.equal(
    resolveWorkspaceRootInProcess(
      { ...baseEnv, WORKSPACE_ROOT: 'relative/path' },
      cwd
    ),
    cwd
  );

  // 6. Relative OCTOCODE_HOME resolves against `cwd`, not process.cwd().
  const relHome = join(cwd, 'rel-home');
  mkdirSync(relHome, { recursive: true });
  writeFileSync(join(relHome, '.env'), `WORKSPACE_ROOT=${fromHomeEnv}\n`);
  assert.equal(
    resolveWorkspaceRootInProcess(
      { HOME: fakeOsHome, OCTOCODE_HOME: 'rel-home' },
      cwd
    ),
    fromHomeEnv
  );
});

test(
  'O1-1b parity: resolveWorkspaceRootInProcess agrees with octocode-mcp config get WORKSPACE_ROOT --json across JSONC, invalid env, and relative OCTOCODE_HOME',
  { skip: !existsSync(nativeBin) },
  () => {
    const dir = realpathSync(tempDir('o1-ws-parity-'));
    const octoHome = join(dir, 'home');
    const cwd = join(dir, 'cwd');
    const fromHomeRc = join(dir, 'home-rc-root');
    const fromHomeEnv = join(dir, 'home-env-root');
    const fromProcEnv = join(dir, 'proc-env-root');
    const relHome = join(cwd, 'rel-octo-home');
    for (const d of [
      octoHome,
      cwd,
      fromHomeRc,
      fromHomeEnv,
      fromProcEnv,
      relHome,
    ]) {
      mkdirSync(d, { recursive: true });
    }

    const askNative = env => {
      const r = spawnSync(
        nativeBin,
        ['config', 'get', 'WORKSPACE_ROOT', '--json'],
        {
          cwd,
          encoding: 'utf8',
          env,
        }
      );
      const parsed = JSON.parse(r.stdout);
      return parsed.value ?? cwd;
    };

    // Case 1: unset -> cwd
    const env1 = { ...process.env, OCTOCODE_HOME: octoHome };
    delete env1.WORKSPACE_ROOT;
    assert.equal(resolveWorkspaceRootInProcess(env1, cwd), askNative(env1));

    // Case 2: JSONC home .octocoderc (BOM + // + /* */ + trailing commas)
    writeFileSync(
      join(octoHome, '.octocoderc'),
      `\uFEFF// comment\n{\n  /* block */\n  "local": {\n    "workspaceRoot": ${JSON.stringify(fromHomeRc)},\n  },\n}\n`
    );
    assert.equal(resolveWorkspaceRootInProcess(env1, cwd), askNative(env1));
    assert.equal(resolveWorkspaceRootInProcess(env1, cwd), fromHomeRc);

    // Case 3: home .env overrides .octocoderc
    writeFileSync(join(octoHome, '.env'), `WORKSPACE_ROOT=${fromHomeEnv}\n`);
    assert.equal(resolveWorkspaceRootInProcess(env1, cwd), askNative(env1));
    assert.equal(resolveWorkspaceRootInProcess(env1, cwd), fromHomeEnv);

    // Case 4: invalid non-blank process WORKSPACE_ROOT shadows home .env and falls through to .octocoderc
    const envInvalid = { ...env1, WORKSPACE_ROOT: 'relative/not-allowed' };
    assert.equal(
      resolveWorkspaceRootInProcess(envInvalid, cwd),
      askNative(envInvalid)
    );
    assert.equal(resolveWorkspaceRootInProcess(envInvalid, cwd), fromHomeRc);

    // Case 5: valid process env overrides home .env
    const envValid = { ...env1, WORKSPACE_ROOT: fromProcEnv };
    assert.equal(
      resolveWorkspaceRootInProcess(envValid, cwd),
      askNative(envValid)
    );
    assert.equal(resolveWorkspaceRootInProcess(envValid, cwd), fromProcEnv);

    // Case 6: relative OCTOCODE_HOME resolves against cwd
    writeFileSync(join(relHome, '.env'), `WORKSPACE_ROOT=${fromHomeEnv}\n`);
    const envRel = { ...env1, OCTOCODE_HOME: 'rel-octo-home' };
    assert.equal(resolveWorkspaceRootInProcess(envRel, cwd), askNative(envRel));
    assert.equal(resolveWorkspaceRootInProcess(envRel, cwd), fromHomeEnv);
  }
);

test(
  'O1-1c: single native binary OCTOCODE_CLI enables contract disk cache and persistent stdio worker without opt-in flags',
  { skip: !existsSync(nativeBin) },
  () => {
    const dir = realpathSync(tempDir('o1-native-override-'));
    const home = join(dir, 'home');
    const fixture = join(dir, 'repo');
    mkdirSync(fixture, { recursive: true });
    writeFileSync(join(fixture, 'needle.ts'), 'export const PINNED_STDIO_OK = 1;\n');
    const libUrl = new URL('../src/runtime/lib.ts', import.meta.url).href;
    const script = `
      import assert from 'node:assert/strict';
      import { existsSync, readdirSync } from 'node:fs';
      import { join } from 'node:path';
      import {
        closeStdioWorker,
        engineDigest,
        octocode,
        prepareGraphRun,
        stdioWorkerPendingCount,
        withEngineRoot,
      } from ${JSON.stringify(libUrl)};
      const limits = await prepareGraphRun();
      assert.ok(limits.graphBatch >= 1);
      const digest = await engineDigest();
      assert.match(digest, /^[0-9a-f]{64}$/);
      const contractsDir = join(process.env.OCTOCODE_HOME, 'cache', 'pinned-cli', 'contracts');
      assert.equal(existsSync(contractsDir), true, 'contract cache dir created for single native OCTOCODE_CLI');
      assert.ok(readdirSync(contractsDir).some(f => f.endsWith('.json')), 'contract cache json written');

      // Exercise an actual tool call without OCTOCODE_GRAPH_STDIO=1 and verify stdio worker picks it up.
      const pendingObserved = [];
      const callPromise = withEngineRoot(${JSON.stringify(fixture)}, () =>
        octocode(['localSearch', '--json', JSON.stringify({ queries: [{ rgCommand: "rg PINNED_STDIO_OK '" + ${JSON.stringify(fixture)} + "'" }] })])
      );
      await new Promise(r => setImmediate(r));
      pendingObserved.push(stdioWorkerPendingCount());
      const answer = await callPromise;
      assert.equal(answer.results[0].data.files.length, 1);
      assert.ok(pendingObserved[0] >= 1, 'single native OCTOCODE_CLI used the persistent serve --stdio worker without opt-in flag');
      await closeStdioWorker();
    `;
    const env = { ...process.env, OCTOCODE_HOME: home, OCTOCODE_CLI: nativeBin };
    delete env.OCTOCODE_GRAPH_CONTRACT_CACHE;
    delete env.OCTOCODE_GRAPH_STDIO;
    const r = spawnSync(
      process.execPath,
      ['--input-type=module', '-e', script],
      { encoding: 'utf8', env }
    );
    assert.equal(r.status, 0, r.stderr || r.stdout);
  }
);

test('O11-a: fragmentJoiner skips structuredClone only for ownedRows without onPage, and isolates onPage/custom-run/shared.data mutations', async () => {
  // 1. ownedRows: true without onPage skips structuredClone on unfragmented rows.
  const ownedRow = { index: 0, data: { rows: [{ id: 'a.ts' }] } };
  const ownedReply = await readResponse('graphQuery', {}, {
    run: async () => ({ results: [ownedRow] }),
    ownedRows: true,
  });
  assert.equal(
    ownedReply.results[0],
    ownedRow,
    'ownedRows without onPage passes unfragmented row through without cloning'
  );

  // 2. Custom run (default ownedRows: false) clones so mutating in onResult cannot corrupt fixture objects.
  const fixtureRow = { index: 0, data: { rows: [{ id: 'orig.ts' }] } };
  await readResponse('graphQuery', {}, {
    run: async () => ({ results: [fixtureRow] }),
    onResult: result => {
      result.data.rows[0].id = 'mutated.ts';
    },
  });
  assert.equal(
    fixtureRow.data.rows[0].id,
    'orig.ts',
    'custom run fixture must remain unmutated by onResult'
  );

  // 3. Even with ownedRows: true, setting onPage forces cloning so onResult cannot corrupt raw page captured by onPage.
  let capturedRaw;
  await readResponse('graphQuery', {}, {
    run: async () => ({ results: [{ index: 0, data: { rows: [{ id: 'raw.ts' }] } }] }),
    ownedRows: true,
    onPage: raw => {
      capturedRaw = raw;
    },
    onResult: result => {
      result.data.rows[0].id = 'changed-after-onPage.ts';
    },
  });
  assert.equal(
    capturedRaw.results[0].data.rows[0].id,
    'raw.ts',
    'onPage retained raw page must not be corrupted by onResult mutations'
  );

  // 4. shared.data nested objects must not alias across sibling rows even with ownedRows: true.
  const sharedMeta = { tags: ['v1'] };
  const sharedReply = await readResponse('localFetch', {}, {
    run: async () => ({
      shared: { data: { meta: sharedMeta } },
      results: [
        { index: 0, data: { a: 1 } },
        { index: 1, data: { a: 2 } },
      ],
    }),
    ownedRows: true,
  });
  sharedReply.results[0].data.meta.tags.push('mutated');
  assert.deepEqual(
    sharedReply.results[1].data.meta.tags,
    ['v1'],
    'mutating one row inherited shared.data must not leak to sibling rows'
  );
});

test('O11-b: evidenceWriter drains ALL sibling files in flush() before rejecting, propagates via ready(), and never emits unhandledRejection', async () => {
  const dir = realpathSync(tempDir('o11-evidence-'));
  const okFile = join(dir, 'pages.jsonl.gz');
  const writer = evidenceWriter();
  void writer.append(okFile, 'line-1\n');
  void writer.append(okFile, 'line-2\n');
  void writer.append(okFile, 'line-3\n');
  await writer.flush();
  assert.deepEqual(
    gunzipSync(readFileSync(okFile)).toString('utf8').trim().split('\n'),
    ['line-1', 'line-2', 'line-3']
  );

  // Multi-file failure: badTarget fails with EISDIR while siblingFile writes a larger payload.
  // flush() must wait for siblingFile to finish writing (allSettled) before rejecting with EISDIR,
  // and ready() must fail fast once the error is recorded.
  const badTarget = join(dir, 'is-a-dir');
  const siblingFile = join(dir, 'sibling.jsonl.gz');
  mkdirSync(badTarget);
  let unhandled = null;
  const onUnhandled = err => {
    unhandled = err;
  };
  process.on('unhandledRejection', onUnhandled);
  try {
    const failing = evidenceWriter();
    void failing.append(badTarget, 'fail-first\n');
    void failing.append(siblingFile, `${'x'.repeat(256 * 1024)}\n`);
    void failing.append(badTarget, 'fail-second\n');
    await assert.rejects(() => failing.flush(), /EISDIR|illegal operation/i);
    // Sibling file MUST be completely drained and readable on disk when flush() rejects.
    assert.equal(
      gunzipSync(readFileSync(siblingFile)).toString('utf8').trim().length,
      256 * 1024
    );
    await assert.rejects(() => failing.ready(), /EISDIR|illegal operation/i);
    assert.equal(unhandled, null, 'rejected queued append must never be unhandled');
  } finally {
    process.off('unhandledRejection', onUnhandled);
  }
});

test('O11-c: eventLogWriter buffers small writes, handles large UTF-8 flushes, ignores post-close appends, and never masks primary errors', async () => {
  const dir = realpathSync(tempDir('o11-event-log-'));
  const file = join(dir, 'events.jsonl');
  writeFileSync(file, '');

  const writer = eventLogWriter(file);
  // Immediate flush for run header.
  writer.append('{"seq":0,"type":"run"}\n', true);
  assert.equal(readFileSync(file, 'utf8'), '{"seq":0,"type":"run"}\n');

  // Small events stay buffered until threshold or flush/close.
  writer.append('{"seq":1,"type":"phase"}\n');
  writer.append('{"seq":2,"type":"tool"}\n');
  assert.equal(
    readFileSync(file, 'utf8'),
    '{"seq":0,"type":"run"}\n',
    'small non-immediate events stay buffered before flush/close'
  );

  // Close flushes buffered lines; any subsequent post-close append (e.g. detached warmup) is a safe no-op.
  writer.close();
  writer.append('{"seq":99,"type":"late-after-close"}\n', true);
  writer.close();
  assert.deepEqual(
    readFileSync(file, 'utf8').trim().split('\n'),
    [
      '{"seq":0,"type":"run"}',
      '{"seq":1,"type":"phase"}',
      '{"seq":2,"type":"tool"}',
    ],
    'post-close append must be ignored and never reopen fd'
  );

  // Large multi-byte UTF-8 payload triggers threshold flush cleanly.
  const bigFile = join(dir, 'big.jsonl');
  writeFileSync(bigFile, '');
  const bigWriter = eventLogWriter(bigFile);
  const bigLine = `${JSON.stringify({ seq: 0, pad: 'ש🚀'.repeat(20_000) })}\n`;
  bigWriter.append(bigLine);
  assert.equal(
    readFileSync(bigFile, 'utf8'),
    bigLine,
    'multi-byte UTF-8 payload exceeding buffer threshold flushes intact'
  );
  bigWriter.close();

  // Primary error is never masked if close() also fails (e.g. target path became a directory).
  const badLog = join(dir, 'dir-as-log');
  mkdirSync(badLog);
  const broken = eventLogWriter(badLog);
  broken.append('{"seq":0}\n');
  await assert.rejects(
    () =>
      withEventLog(broken, async () => {
        throw new Error('primary-pipeline-failure');
      }),
    /primary-pipeline-failure/
  );
});

test('O11-d: package-closure memoizes readPackage/ownerOf per invocation without cross-call stale state and handles missing root safely', () => {
  const root = realpathSync(tempDir('o11-pkg-memo-'));
  const nm = join(root, 'node_modules');
  mkdirSync(join(root, 'src'), { recursive: true });
  mkdirSync(join(nm, 'pkg-a', 'sub', 'deep'), { recursive: true });
  mkdirSync(join(nm, 'pkg-b'), { recursive: true });
  writeFileSync(join(root, 'src', 'app.ts'), "import 'pkg-a'; import 'pkg-b';\n");
  writeFileSync(
    join(nm, 'pkg-a', 'package.json'),
    JSON.stringify({ name: 'pkg-a', version: '1.0.0', main: 'index.js' })
  );
  writeFileSync(
    join(nm, 'pkg-a', 'index.js'),
    "require('./sub/deep/one.js'); require('./sub/deep/two.js');\n"
  );
  writeFileSync(
    join(nm, 'pkg-a', 'sub', 'deep', 'one.js'),
    "require('pkg-b'); module.exports = 1;\n"
  );
  writeFileSync(
    join(nm, 'pkg-a', 'sub', 'deep', 'two.js'),
    'module.exports = 2;\n'
  );
  writeFileSync(
    join(nm, 'pkg-b', 'package.json'),
    JSON.stringify({ name: 'pkg-b', version: '2.0.0', main: 'index.js' })
  );
  writeFileSync(join(nm, 'pkg-b', 'index.js'), 'module.exports = 3;\n');

  const memo = createClosureMemo();
  const c = installedClosure('pkg-a', join(root, 'src'), 'import', {
    cache: false,
    memo,
  });
  assert.equal(typeof c, 'object');
  assert.equal(c.files, 4);
  assert.deepEqual(c.packages.toSorted(), ['pkg-a@1.0.0', 'pkg-b@2.0.0']);
  assert.ok(memo.packages.has(join(nm, 'pkg-a')), 'readPackage memo populated');
  assert.ok(
    memo.owners.has(join(nm, 'pkg-a', 'sub', 'deep')),
    'ownerOf memo populated for nested dir'
  );
  assert.equal(
    memo.owners.get(join(nm, 'pkg-a', 'sub', 'deep'))?.dir,
    join(nm, 'pkg-a')
  );

  // measurePackages uses a fresh memo per invocation: editing pkg-b version is reflected on the next call.
  const D = {
    files: [{ id: 'src/app.ts', language: 'typescript' }],
    externals: [
      { id: 'pkg:pkg-a', files: ['src/app.ts'], kinds: { 'src/app.ts': ['import'] } },
      { id: 'pkg:pkg-b', files: ['src/app.ts'], kinds: { 'src/app.ts': ['import'] } },
    ],
  };
  const first = measurePackages(D, { root, bases: [root], cache: false });
  assert.equal(first[1].bytesEvidence.version, '2.0.0');

  writeFileSync(
    join(nm, 'pkg-b', 'package.json'),
    JSON.stringify({ name: 'pkg-b', version: '2.1.0', main: 'index.js' })
  );
  const second = measurePackages(D, { root, bases: [root], cache: false });
  assert.equal(
    second[1].bytesEvidence.version,
    '2.1.0',
    'fresh per-invocation memo must observe updated package.json'
  );

  // Missing root must never throw out of measurePackages (prevents unhandledRejection when overlapped with readLinks).
  const missingRoot = join(root, '..', 'does-not-exist-o11d');
  const graceful = measurePackages(D, {
    root: missingRoot,
    bases: [missingRoot],
    cache: false,
  });
  assert.equal(graceful.length, 2);
  assert.equal(graceful[0].bytes, null);
});
