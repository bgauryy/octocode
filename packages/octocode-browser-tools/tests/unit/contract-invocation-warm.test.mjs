import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { z } from 'zod';

const pkgRoot = resolve(import.meta.dirname, '../..');
const tmpBase = resolve(pkgRoot, '../../.octocode/tmp');
mkdirSync(tmpBase, { recursive: true, mode: 0o700 });
const work = mkdtempSync(join(tmpBase, 'octo-contract-inv-warm-'));
test.after(() => rmSync(work, { recursive: true, force: true }));

// Compile owned TypeScript sources into temp ESM modules so tests run directly against src/
// without requiring a full dist/ build.
const entrySource = `
export {
  chromeAdvertisedSchemaFor,
  chromeCommands,
  chromeGuideTopics,
  chromeSchemaFor,
  resolveGuideTopic,
} from ${JSON.stringify(join(pkgRoot, 'src/contract/chrome.ts'))};
export { spec, main } from ${JSON.stringify(join(pkgRoot, 'src/adapter.ts'))};
export {
  createCancelledError,
  invoke,
  stopEngine,
  targetPortKeys,
} from ${JSON.stringify(join(pkgRoot, 'src/invocation.ts'))};
export {
  DEFAULT_PORT_LOCK_TIMEOUT_MS,
  withPortLock,
} from ${JSON.stringify(join(pkgRoot, 'src/engine/port-lock.mts'))};
export {
  machineSessionFile,
  resolveOctocodeHome,
} from ${JSON.stringify(join(pkgRoot, 'src/engine/session-registry.mts'))};
export {
  writeAtomic,
  createSession,
  openSession,
} from ${JSON.stringify(join(pkgRoot, 'src/engine/session-store.mts'))};
export {
  registerOn,
} from ${JSON.stringify(resolve(pkgRoot, '../mcp-to-cli/src/index.ts'))};
`;

const engineResolvePlugin = {
  name: 'resolve-generated-engine-files',
  setup(b) {
    b.onResolve({ filter: /^\.\/octocode-config\.mjs$/ }, () => ({
      path: resolve(pkgRoot, '../octocode-config/dist/index.js'),
    }));
    b.onResolve({ filter: /^\.\/chrome-contract\.mjs$/ }, () => ({
      path: join(pkgRoot, 'src/contract/chrome.ts'),
    }));
  },
};

const bundleFile = join(work, 'bundle.mjs');
await build({
  stdin: {
    contents: entrySource,
    resolveDir: pkgRoot,
    sourcefile: 'contract-invocation-warm-entry.ts',
  },
  outfile: bundleFile,
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  plugins: [engineResolvePlugin],
  alias: {
    '@octocodeai/mcp-to-cli': resolve(pkgRoot, '../mcp-to-cli/src/index.ts'),
  },
  banner: {
    js: "import { createRequire as bundleRequire } from 'node:module'; const require = bundleRequire(import.meta.url);",
  },
});

const mod = await import(pathToFileURL(bundleFile).href);

// Also build cdp-sandbox.mts with generated engine files resolved so we can
// test warmSandboxSpawnConfig directly against src/ without running tools/build.mjs.
const sandboxBundleFile = join(work, 'sandbox-bundle.mjs');
await build({
  entryPoints: [join(pkgRoot, 'src/engine/cdp-sandbox.mts')],
  outfile: sandboxBundleFile,
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  plugins: [engineResolvePlugin],
  banner: {
    js: "import { createRequire as bundleRequire } from 'node:module'; const require = bundleRequire(import.meta.url);",
  },
});
const sandboxMod = await import(pathToFileURL(sandboxBundleFile).href);

test('advertised query requires file and advertised script requires file + acknowledge while keeping all descriptions and budget invariants', () => {
  const queryJson = z.toJSONSchema(mod.chromeAdvertisedSchemaFor('query'), {
    io: 'input',
  });
  assert.ok(
    Array.isArray(queryJson.required) && queryJson.required.includes('file'),
    `query must advertise file as required: ${JSON.stringify(queryJson.required)}`
  );
  const queryMissing = mod.chromeSchemaFor('query').safeParse({});
  assert.equal(queryMissing.success, false);
  assert.match(JSON.stringify(queryMissing.error.issues), /file is required/);

  const scriptJson = z.toJSONSchema(mod.chromeAdvertisedSchemaFor('script'), {
    io: 'input',
  });
  assert.ok(
    Array.isArray(scriptJson.required) &&
      scriptJson.required.includes('file') &&
      scriptJson.required.includes('acknowledge'),
    `script must advertise file and acknowledge as required: ${JSON.stringify(scriptJson.required)}`
  );
  assert.equal(mod.chromeSchemaFor('script').safeParse({}).success, false);
  assert.equal(
    mod.chromeSchemaFor('script').safeParse({ file: 'probe.mjs' }).success,
    false
  );
  assert.equal(
    mod
      .chromeSchemaFor('script')
      .safeParse({ file: 'probe.mjs', acknowledge: true }).success,
    true
  );

  // Runtime connection schema is strict (accepts closeTab, keepTab, stealth; rejects unknown keys),
  // while advertised connection omits those 3 keys so the 15-tool surface stays under its 5,300-token budget.
  const runConn = z.toJSONSchema(mod.chromeAdvertisedSchemaFor('run'), {
    io: 'input',
  }).properties.connection;
  for (const key of [
    'port',
    'target',
    'targetUrl',
    'group',
    'groupIndex',
    'newTab',
  ]) {
    assert.ok(runConn.properties[key], `missing connection.${key}`);
    assert.ok(
      typeof runConn.properties[key].description === 'string' &&
        runConn.properties[key].description.length > 0,
      `missing description on connection.${key}`
    );
  }
  assert.equal(
    mod.chromeSchemaFor('run').safeParse({
      plan: { steps: [{ op: 'wait', ms: 1 }] },
      connection: { closeTab: true, keepTab: false, stealth: true },
    }).success,
    true
  );
  assert.equal(
    mod.chromeSchemaFor('run').safeParse({
      plan: { steps: [{ op: 'wait', ms: 1 }] },
      connection: { unknownKey: true },
    }).success,
    false
  );

  // Protocol still advertises only port in connection.
  const protocolConn = z.toJSONSchema(
    mod.chromeAdvertisedSchemaFor('protocol'),
    { io: 'input' }
  ).properties.connection;
  assert.deepEqual(Object.keys(protocolConn.properties), ['port']);

  // schema.topic keeps canonical enum and mentions aliases in description.
  const schemaTopic = z.toJSONSchema(mod.chromeAdvertisedSchemaFor('schema'), {
    io: 'input',
  }).properties.topic;
  assert.deepEqual(
    [...schemaTopic.enum].sort(),
    [...mod.chromeGuideTopics].sort()
  );
  assert.match(schemaTopic.description, /alias/i);

  // Every advertised property across all 15 tools has a description and stays within surface-budget ceilings.
  const missingDescriptions = [];
  const walk = (node, path, defs) => {
    for (const [key, value] of Object.entries(node?.properties ?? {})) {
      const ref = value.$ref
        ? { ...defs[value.$ref.replace('#/$defs/', '')], ...value }
        : value;
      if (!ref.description) missingDescriptions.push(`${path}.${key}`);
      walk(value, `${path}.${key}`, defs);
    }
    if (node?.items) walk(node.items, `${path}[]`, defs);
    for (const one of node?.anyOf ?? []) walk(one, path, defs);
  };
  const SAFE_INT = Number.MAX_SAFE_INTEGER;
  const trim = (node, root = true) => {
    if (Array.isArray(node)) return node.map(item => trim(item, false));
    if (node === null || typeof node !== 'object') return node;
    return Object.fromEntries(
      Object.entries(node)
        .filter(
          ([key, value]) =>
            !(root && key === '$schema') &&
            !(
              (key === 'maximum' && value === SAFE_INT) ||
              (key === 'minimum' && value === -SAFE_INT)
            )
        )
        .map(([key, value]) => [key, trim(value, false)])
    );
  };
  let totalChars = 0;
  const fullConnSizes = [];
  for (const [name, description] of Object.entries(mod.chromeCommands)) {
    const schema = trim(
      z.toJSONSchema(mod.chromeAdvertisedSchemaFor(name), {
        io: 'input',
      })
    );
    walk(schema, name, schema.$defs ?? {});
    totalChars += JSON.stringify({
      name,
      description,
      inputSchema: schema,
    }).length;
    if (schema.properties?.connection && name !== 'protocol') {
      fullConnSizes.push(JSON.stringify(schema.properties.connection).length);
    }
  }
  assert.deepEqual(missingDescriptions, []);
  assert.ok(
    totalChars <= 19200 * 1.1,
    `advertised surface ${totalChars} exceeds 10% budget ceiling (21120)`
  );
  assert.equal(new Set(fullConnSizes).size, 1);
  assert.ok(
    fullConnSizes[0] <= totalChars * 0.05,
    `connection schema ${fullConnSizes[0]} exceeds 5% of ${totalChars}`
  );
  assert.ok(
    fullConnSizes[0] * fullConnSizes.length <= totalChars * 0.25,
    `total connection schemas exceed 25% of ${totalChars}`
  );
});

test('targetPortKeys extracts ports from --port=, --from-port, --from-port=, --to-port, --to-port= and cookies', () => {
  assert.deepEqual(mod.targetPortKeys({ args: ['--port=9222'] }), ['9222']);
  assert.deepEqual(mod.targetPortKeys({ args: ['--port', '9224'] }), ['9224']);
  assert.deepEqual(
    mod.targetPortKeys({ args: ['--from-port', '9222', '--to-port=9223'] }),
    ['9222', '9223']
  );
  assert.deepEqual(
    mod.targetPortKeys({ args: ['--from-port=9333', '--to-port', '9222'] }),
    ['9222', '9333']
  );
  assert.deepEqual(
    mod.targetPortKeys({
      port: 9222,
      cookies: { from: { port: 9333, sourcePort: 9444 } },
    }),
    ['9222', '9333', '9444']
  );
});

test('normalized AbortError across wait {ms} and portQueues carries AbortError name + structured CANCELLED payload', async () => {
  // Pre-aborted Lane 1 timer
  const pre = new AbortController();
  pre.abort('user cancelled');
  await assert.rejects(
    () => mod.invoke('wait', { ms: 500 }, pre.signal),
    err => {
      assert.equal(err.name, 'AbortError');
      assert.equal(err.errorCode, 'CANCELLED');
      assert.equal(err.cancelled, true);
      assert.equal(err.structuredContent?.ok, false);
      assert.equal(err.structuredContent?.errorCode, 'CANCELLED');
      assert.equal(err.structuredContent?.cancelled, true);
      return true;
    }
  );

  // Mid-wait Lane 1 timer abort
  const mid = new AbortController();
  const pendingWait = mod.invoke('wait', { ms: 5000 }, mid.signal);
  setTimeout(() => mid.abort(), 20);
  await assert.rejects(
    () => pendingWait,
    err => {
      assert.equal(err.name, 'AbortError');
      assert.equal(err.errorCode, 'CANCELLED');
      assert.equal(err.cancelled, true);
      assert.equal(err.structuredContent?.errorCode, 'CANCELLED');
      return true;
    }
  );

  // Verify registerOn surfaces structuredContent with isError: true when a command throws structured error
  const registered = new Map();
  mod.registerOn(
    {
      registerTool: (name, config, callback) => {
        registered.set(name, { config, callback });
      },
    },
    mod.spec
  );
  const waitTool = registered.get('wait');
  const abortedMcp = new AbortController();
  abortedMcp.abort();
  const mcpReply = await waitTool.callback(
    { ms: 500 },
    { signal: abortedMcp.signal }
  );
  assert.equal(mcpReply.isError, true);
  assert.equal(mcpReply.structuredContent?.ok, false);
  assert.equal(mcpReply.structuredContent?.errorCode, 'CANCELLED');
  assert.equal(mcpReply.structuredContent?.cancelled, true);
});

test('adapter main treats word "mcp" as MCP mode alias for --mcp', async () => {
  await assert.rejects(
    () => mod.main(['mcp', '--preset', 'full']),
    /Usage: octocode-browser-tools --mcp/
  );
});

test('port-lock atomically reclaims dead-PID lock under concurrent contenders, enforces timeout, and respects OCTOCODE_HOME', async () => {
  const lockWork = mkdtempSync(join(work, 'lock-test-'));
  const fakeHome = join(lockWork, 'octo-home');
  const fakeWs = join(lockWork, 'ws');
  mkdirSync(fakeWs, { recursive: true });
  const prevHome = process.env.OCTOCODE_HOME;
  const prevMachineDir = process.env.OCTO_MACHINE_LOCK_DIR;
  try {
    process.env.OCTOCODE_HOME = fakeHome;
    delete process.env.OCTO_MACHINE_LOCK_DIR;
    assert.equal(mod.resolveOctocodeHome(), fakeHome);
    assert.equal(
      mod.machineSessionFile('9222'),
      join(fakeHome, 'chrome-devtools', 'sessions', 'cdp-session-9222.json')
    );

    // Plant a dead-PID lock under workspace tmp locks dir
    const wsLocks = join(
      fakeWs,
      '.octocode',
      'octocode-browser-tools',
      'tmp',
      'locks'
    );
    const deadLockDir = join(wsLocks, 'port-9445.lock');
    mkdirSync(deadLockDir, { recursive: true, mode: 0o700 });
    writeFileSync(
      join(deadLockDir, 'owner.json'),
      JSON.stringify({ pid: 999999, token: 'dead-token', startedAt: 1 })
    );

    // 6 concurrent contenders race to reclaim the dead lock; critical sections must NEVER overlap
    let active = 0;
    let maxActive = 0;
    const completed = [];
    await Promise.all(
      Array.from({ length: 6 }, (_, i) =>
        mod.withPortLock(
          9445,
          async () => {
            active++;
            maxActive = Math.max(maxActive, active);
            await new Promise(r => setTimeout(r, 15));
            completed.push(i);
            active--;
          },
          undefined,
          fakeWs
        )
      )
    );
    assert.equal(maxActive, 1, 'port lock must guarantee mutual exclusion');
    assert.equal(completed.length, 6);
    assert.equal(existsSync(deadLockDir), false);
    // No leaked .stale.* or .released.* directories remain
    assert.deepEqual(readdirSync(wsLocks), []);

    // Bounded lock wait timeout when a live PID holds the lock
    assert.equal(mod.DEFAULT_PORT_LOCK_TIMEOUT_MS, 60_000);
    const liveLockDir = join(wsLocks, 'port-9446.lock');
    mkdirSync(liveLockDir, { recursive: true, mode: 0o700 });
    writeFileSync(
      join(liveLockDir, 'owner.json'),
      JSON.stringify({
        pid: process.pid,
        token: 'live-holder',
        startedAt: Date.now(),
        workspace: fakeWs,
      })
    );
    await assert.rejects(
      () => mod.withPortLock(9446, async () => {}, undefined, fakeWs, 60),
      err => {
        assert.equal(err.code, 'ETIMEDOUT');
        assert.match(err.message, /Timed out after 60ms/);
        return true;
      }
    );
    rmSync(liveLockDir, { recursive: true, force: true });
  } finally {
    if (prevHome === undefined) delete process.env.OCTOCODE_HOME;
    else process.env.OCTOCODE_HOME = prevHome;
    if (prevMachineDir === undefined) delete process.env.OCTO_MACHINE_LOCK_DIR;
    else process.env.OCTO_MACHINE_LOCK_DIR = prevMachineDir;
  }
});

test('session-store writeAtomic writes full buffers atomically and cleans temp files on failure', () => {
  const storeDir = mkdtempSync(join(work, 'store-test-'));
  const target = join(storeDir, 'large.bin');
  const payload = Buffer.alloc(2 * 1024 * 1024, 0x5a);
  payload.write('OCTOCODE-START', 0);
  payload.write('OCTOCODE-END', payload.length - 12);

  mod.writeAtomic(target, payload);
  const actual = readFileSync(target);
  assert.equal(Buffer.compare(actual, payload), 0);
  assert.deepEqual(readdirSync(storeDir), ['large.bin']);

  // Failing rename (target is a directory) must clean up temp file
  const dirTarget = join(storeDir, 'existing-dir');
  mkdirSync(dirTarget);
  assert.throws(() => mod.writeAtomic(dirTarget, 'should-fail'));
  assert.deepEqual(
    readdirSync(storeDir).filter(name => name.includes('.tmp-')),
    []
  );
});

test('cdp-sandbox warmSandboxSpawnConfig does not mutate process.cwd and exports MAX_TOTAL_WARM_WORKERS = 8', () => {
  assert.equal(sandboxMod.MAX_TOTAL_WARM_WORKERS, 8);
  const targetWs = mkdtempSync(join(work, 'sandbox-ws-'));
  const beforeCwd = process.cwd();
  const cfg = sandboxMod.warmSandboxSpawnConfig(targetWs);
  assert.equal(process.cwd(), beforeCwd);
  assert.ok(
    cfg.execArgs.some(arg =>
      arg.startsWith(
        `--allow-fs-write=${join(targetWs, '.octocode', 'octocode-browser-tools', 'tmp')}`
      )
    ),
    `expected write permission scoped to ${targetWs}`
  );
});
