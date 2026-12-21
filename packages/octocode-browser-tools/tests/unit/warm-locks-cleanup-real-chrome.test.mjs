// Warm `node --permission` runner pool, machine-wide cross-checkout port locks,
// external DevTools debugger contention diagnostics, cache-dir pruning, core
// schema sync, and automatic isolated-Chrome cleanup on closeChrome() / MCP disconnect
// / deleted scratch workspaces.
import { DIE_WITH_PARENT } from '../fixtures/die-with-parent.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile, spawn, spawnSync } from 'node:child_process';
import { subscribe, unsubscribe } from 'node:diagnostics_channel';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { promisify } from 'node:util';
import { chrome, closeChrome } from '../../dist/runtime.js';
import { connectStdio } from '../fixtures/mcp-client.mjs';
import {
  RUN_DIR_MAX_AGE_DAYS,
  pruneOldRunDirs,
} from '../../dist/engine/sandbox-staging.mjs';
import { withPortLock } from '../../dist/engine/port-lock.mjs';
import { updateSessionMeta } from '../../dist/engine/session-meta.mjs';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const runExec = promisify(execFile);
const pkg = join(import.meta.dirname, '../..');
const bin = join(pkg, 'bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...(process.env.PATH ?? '')
    .split(delimiter)
    .flatMap(dir =>
      ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
    ),
];
const skipChrome = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

async function waitForProcessExit(pid, timeoutMs = 8000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline && alive(pid)) {
    await new Promise(r => setTimeout(r, 100));
  }
  return !alive(pid);
}

test('schema sync, cache-dir pruning, cross-checkout machine locks, and debugger contention diagnostic', async () => {
  // 1. Core schema sync: PAGEHTML_SHADOW advertises open and closed shadow roots.
  const schemaReply = await chrome.schema({
    command: 'check',
    recipe: 'page-html',
  });
  const schemaText = JSON.stringify(schemaReply);
  assert.match(schemaText, /Serialize open and closed shadow roots\./);

  // 2. pruneOldRunDirs cleans expired adapter / evidence-index / protocol / plans entries.
  const scratch = realpathSync(
    mkdtempSync(join(tmpdir(), 'octo-prune-cache-'))
  );
  try {
    const now = Date.now();
    const day = 24 * 60 * 60 * 1000;
    const oldTime = (now - (RUN_DIR_MAX_AGE_DAYS + 2) * day) / 1000;
    const freshTime = (now - day / 4) / 1000;
    const oldEntries = [];
    const freshEntries = [];
    for (const sub of ['adapter', 'evidence-index', 'protocol', 'plans']) {
      const base = join(scratch, sub);
      mkdirSync(base, { recursive: true });
      const oldItem = join(base, `old-${sub}`);
      mkdirSync(oldItem);
      utimesSync(oldItem, oldTime, oldTime);
      oldEntries.push(oldItem);
      const freshItem = join(base, `fresh-${sub}`);
      mkdirSync(freshItem);
      utimesSync(freshItem, freshTime, freshTime);
      freshEntries.push(freshItem);
    }
    const removed = pruneOldRunDirs(scratch, now, '');
    assert.deepEqual(removed.sort(), oldEntries.sort());
    for (const kept of freshEntries) assert.ok(statSync(kept).isDirectory());
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }

  // 3. Machine-wide per-port lock coordinates two completely separate workspace directories.
  const machineLockRoot = realpathSync(
    mkdtempSync(join(tmpdir(), 'octo-machine-lock-'))
  );
  const checkoutA = join(machineLockRoot, 'checkout-a');
  const checkoutB = join(machineLockRoot, 'checkout-b');
  mkdirSync(checkoutA, { recursive: true });
  mkdirSync(checkoutB, { recursive: true });
  const sharedLog = join(machineLockRoot, 'events.log');
  const port = await freePort();
  const workerScript = join(machineLockRoot, 'holder.mjs');
  const portLockUrl = new URL(
    '../../dist/engine/port-lock.mjs',
    import.meta.url
  ).href;
  writeFileSync(
    workerScript,
    `import { appendFileSync } from 'node:fs';
import { withPortLock } from ${JSON.stringify(portLockUrl)};
const [label, port, logFile] = process.argv.slice(2);
await withPortLock(port, async () => {
  appendFileSync(logFile, label + ':start\\n');
  await new Promise(r => setTimeout(r, 180));
  appendFileSync(logFile, label + ':end\\n');
});
`
  );
  try {
    await Promise.all([
      runExec(process.execPath, [workerScript, 'A', port, sharedLog], {
        cwd: checkoutA,
        env: {
          ...process.env,
          OCTO_MACHINE_LOCK_DIR: join(machineLockRoot, 'locks'),
        },
      }),
      runExec(process.execPath, [workerScript, 'B', port, sharedLog], {
        cwd: checkoutB,
        env: {
          ...process.env,
          OCTO_MACHINE_LOCK_DIR: join(machineLockRoot, 'locks'),
        },
      }),
    ]);
    const events = readFileSync(sharedLog, 'utf8').trim().split('\n');
    assert.equal(events.length, 4);
    assert.ok(
      (events[0] === 'A:start' &&
        events[1] === 'A:end' &&
        events[2] === 'B:start' &&
        events[3] === 'B:end') ||
        (events[0] === 'B:start' &&
          events[1] === 'B:end' &&
          events[2] === 'A:start' &&
          events[3] === 'A:end'),
      `expected non-overlapping cross-checkout execution, got ${events.join(', ')}`
    );
    // Verify in-process withPortLock reentrancy still works cleanly.
    const nested = await withPortLock(port, () => 42);
    assert.equal(nested, 42);
  } finally {
    rmSync(machineLockRoot, { recursive: true, force: true });
  }

  // 4. External DevTools debugger contention diagnostic when webSocketDebuggerUrl is omitted.
  const stubServer = createServer((req, res) => {
    res.setHeader('content-type', 'application/json');
    if (req.url === '/json/version') {
      res.end(
        JSON.stringify({
          Browser: 'Chrome/158.0.0.0',
          webSocketDebuggerUrl: 'ws://127.0.0.1:1/devtools/browser/fake',
        })
      );
      return;
    }
    if (req.url === '/json' || req.url === '/json/list') {
      res.end(
        JSON.stringify([
          {
            id: 'LOCKED_TAB_1',
            type: 'page',
            title: 'Busy Tab',
            url: 'http://127.0.0.1/busy',
          },
        ])
      );
      return;
    }
    res.statusCode = 404;
    res.end('{}');
  });
  await new Promise(r => stubServer.listen(0, '127.0.0.1', r));
  const stubPort = stubServer.address().port;
  const stubCwd = realpathSync(
    mkdtempSync(join(tmpdir(), 'octo-debugger-stub-'))
  );
  // The stub stands for a browser the user let this workspace attach to (open with attach and acknowledge).
  updateSessionMeta(
    stubPort,
    { browserEndpoint: '/devtools/browser/fake' },
    stubCwd
  );
  const prevCwd = process.cwd();
  process.chdir(stubCwd);
  try {
    await assert.rejects(
      () =>
        chrome.run({
          connection: { port: stubPort },
          plan: {
            steps: [{ op: 'extract', selector: 'h1', fields: ['text'] }],
          },
        }),
      err => {
        assert.match(err.message, /external DevTools debugger/i);
        assert.match(err.message, /proxy/);
        return true;
      }
    );
  } finally {
    closeChrome();
    process.chdir(prevCwd);
    stubServer.close();
    rmSync(stubCwd, { recursive: true, force: true });
  }
});

test(
  'warm sandboxed runner reuses one worker under --permission and closeChrome/MCP/deleted-cwd clean up Chrome processes',
  { skip: skipChrome, timeout: 240000 },
  async () => {
    const web = spawn(
      process.execPath,
      [
        ...DIE_WITH_PARENT,
        '-e',
        `require('node:http').createServer((req, res) => {
          res.setHeader('content-type', 'text/html');
          if (req.url === '/inline') {
            res.end('<!doctype html><input id="promo" aria-label="Promo" value="" /><button id="apply" onclick="document.getElementById(\\'msg\\').textContent=\\'PROMO:\\'+document.getElementById(\\x27promo\\x27).value">Apply</button><span id="msg">none</span>');
            return;
          }
          res.end('<!doctype html><title>Warm Test</title><h1>Warm Ready</h1><iframe src="/inline"></iframe><button id="go" onclick="history.pushState({}, \\'\\', \\'/spa-done\\'); document.querySelector(\\'h1\\').textContent=\\'SPA Done\\';">Go</button>');
        }).listen(0, '127.0.0.1', function () { console.log(this.address().port); });`,
      ],
      { stdio: ['pipe', 'pipe', 'inherit'] }
    );
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(String(chunk).trim()))
    );
    web.stdout.unref();
    web.stdin.unref();
    web.unref();
    const pageUrl = `http://127.0.0.1:${webPort}/`;

    try {
      // Part A: Warm runner speed, `--permission` enforcement, and automatic closeChrome() teardown (including cdp-proxy).
      const cwdA = realpathSync(
        mkdtempSync(join(tmpdir(), 'octo-warm-close-'))
      );
      const portA = Number(await freePort());
      const proxyPortA = Number(await freePort());
      const prevCwd = process.cwd();
      process.chdir(cwdA);
      let chromePidA = 0;
      let proxyPidA = 0;
      const profileDirA = join(
        cwdA,
        '.octocode/octocode-browser-tools/tmp/browser-state',
        `cdp-chrome-profile-${portA}`
      );
      try {
        const opened = await chrome.open({
          port: portA,
          url: pageUrl,
          headless: true,
        });
        assert.equal(opened.data.status, 'BROWSER_READY');
        assert.equal(opened.data.isolated, true);
        assert.equal(opened.data.reused, false);
        const sessionJson = JSON.parse(
          readFileSync(
            join(
              cwdA,
              '.octocode/octocode-browser-tools/tmp/browser-state',
              `cdp-session-${portA}.json`
            ),
            'utf8'
          )
        );
        chromePidA = sessionJson.pid;
        assert.ok(chromePidA > 0 && alive(chromePidA));
        assert.ok(existsSync(profileDirA));

        // Start a cdp-proxy on portA so we prove closeChrome() tears down the proxy too.
        const proxied = await chrome.proxy({
          action: 'start',
          port: portA,
          listenPort: proxyPortA,
        });
        assert.equal(proxied.ok, true);
        const proxyState = JSON.parse(
          readFileSync(
            join(
              cwdA,
              '.octocode/octocode-browser-tools/tmp/browser-state',
              `cdp-proxy-${portA}.json`
            ),
            'utf8'
          )
        );
        proxyPidA = proxyState.pid;
        assert.ok(proxyPidA > 0 && alive(proxyPidA));

        // First call warms the sandboxed worker; subsequent calls run over IPC with zero spawns. Every process this
        // test process starts is published on node:child_process's diagnostics channel, so the counts are exact.
        const started = [];
        const onStart = ({ process: child }) => started.push(child);
        subscribe('child_process', onStart);
        try {
          const firstTargets = await chrome.tabs({
            port: portA,
          });
          assert.equal(firstTargets.ok, true);
          const warmWorkers = started.filter(child =>
            child.spawnargs?.some(arg => arg.endsWith('warm-runner.mjs'))
          );
          assert.equal(
            warmWorkers.length,
            1,
            'the first call starts one warm worker'
          );
          const startedBeforeWarm = started.length;
          for (let i = 0; i < 4; i++) {
            const tReply = await chrome.tabs({ port: portA });
            assert.equal(tReply.ok, true);
          }
          assert.deepEqual(
            started.slice(startedBeforeWarm).map(child => child.spawnargs),
            [],
            'later calls start no process: they run on the warm worker'
          );
          assert.equal(
            warmWorkers[0].exitCode ?? warmWorkers[0].signalCode,
            null,
            'the warm worker the first call started is still running'
          );
        } finally {
          unsubscribe('child_process', onStart);
        }

        // Exercise run (including same-origin inline frame.url + SPA relative after.url), cdp, snapshot, and screenshot through the warm worker.
        const runReply = await chrome.run({
          connection: { port: portA },
          plan: {
            steps: [
              { op: 'wait', selector: '#go' },
              {
                op: 'act',
                action: 'fill',
                selector: '#promo',
                value: 'VIP10',
                frame: { url: '/inline' },
              },
              {
                op: 'act',
                action: 'click',
                selector: '#apply',
                frame: { url: '/inline' },
                after: { text: 'PROMO:VIP10' },
              },
              {
                op: 'act',
                action: 'click',
                selector: '#go',
                after: { url: '/spa-done', text: 'SPA Done' },
              },
              { op: 'extract', selector: 'h1', fields: ['text'] },
            ],
          },
        });
        assert.equal(runReply.ok, true);
        assert.equal(runReply.flow.completedSteps, 5);
        const captureManifest = JSON.parse(
          readFileSync(runReply.evidence, 'utf8')
        );
        assert.match(
          readFileSync(captureManifest.logs.stderr, 'utf8'),
          /sandboxed \(warm node /
        );

        const cdpReply = await chrome.cdp({
          connection: { port: portA },
          method: 'Browser.getVersion',
        });
        assert.equal(cdpReply.ok, true);

        const snapReply = await chrome.check({
          recipe: 'page-snapshot',
          connection: { port: portA },
        });
        assert.equal(snapReply.ok, true);

        const shotReply = await chrome.check({
          recipe: 'page-screenshot',
          connection: { port: portA },
        });
        assert.equal(shotReply.ok, true);

        // Now call closeChrome() WITHOUT calling cleanup: both Chrome and cdp-proxy must exit and profile must be removed.
        closeChrome();
        assert.ok(
          await waitForProcessExit(chromePidA, 6000),
          'Chrome exited on closeChrome()'
        );
        assert.ok(
          await waitForProcessExit(proxyPidA, 6000),
          'cdp-proxy exited on closeChrome()'
        );
        assert.ok(
          !existsSync(profileDirA),
          'isolated profile removed on closeChrome()'
        );
      } finally {
        closeChrome();
        if (chromePidA && alive(chromePidA)) {
          try {
            process.kill(chromePidA, 'SIGKILL');
          } catch {
            // Already gone.
          }
        }
        if (proxyPidA && alive(proxyPidA)) {
          try {
            process.kill(proxyPidA, 'SIGKILL');
          } catch {
            // Already gone.
          }
        }
        process.chdir(prevCwd);
        rmSync(cwdA, { recursive: true, force: true });
      }

      // Part B: MCP stdio server automatically cleans up its launched isolated Chrome when client disconnects.
      const cwdB = realpathSync(
        mkdtempSync(join(tmpdir(), 'octo-mcp-disconnect-'))
      );
      const portB = Number(await freePort());
      let chromePidB = 0;
      const profileDirB = join(
        cwdB,
        '.octocode/octocode-browser-tools/tmp/browser-state',
        `cdp-chrome-profile-${portB}`
      );
      try {
        const client = await connectStdio({
          command: process.execPath,
          args: [bin, '--mcp'],
          cwd: cwdB,
        });
        const openMcp = await client.callTool({
          name: 'open',
          arguments: {
            port: portB,
            url: pageUrl,
            headless: true,
          },
        });
        assert.ok(!openMcp.isError);
        const sessionJsonB = JSON.parse(
          readFileSync(
            join(
              cwdB,
              '.octocode/octocode-browser-tools/tmp/browser-state',
              `cdp-session-${portB}.json`
            ),
            'utf8'
          )
        );
        chromePidB = sessionJsonB.pid;
        assert.ok(chromePidB > 0 && alive(chromePidB));

        // Closing the MCP client closes stdio, triggering MCP stop() -> closeChromeSession().
        await client.close();
        assert.ok(
          await waitForProcessExit(chromePidB, 8000),
          'isolated Chrome exited automatically when MCP stdio disconnected'
        );
        for (let i = 0; i < 30 && existsSync(profileDirB); i++) {
          await new Promise(r => setTimeout(r, 100));
        }
        assert.ok(
          !existsSync(profileDirB),
          'MCP disconnect removed isolated profile'
        );
      } finally {
        if (chromePidB && alive(chromePidB)) {
          try {
            process.kill(chromePidB, 'SIGKILL');
          } catch {
            // Already gone.
          }
        }
        rmSync(cwdB, { recursive: true, force: true });
      }

      // Part C: Orphaned package Chrome whose scratch workspace directory was deleted is still recovered & cleaned up.
      const orphanRoot = realpathSync(
        mkdtempSync(join(tmpdir(), 'octo-deleted-cwd-'))
      );
      const scratchCwd = join(orphanRoot, 'ephemeral-workspace');
      const otherCwd = join(orphanRoot, 'other-workspace');
      const machineSessions = join(orphanRoot, 'machine-sessions');
      mkdirSync(scratchCwd, { recursive: true });
      mkdirSync(otherCwd, { recursive: true });
      const portC = await freePort();
      let chromePidC = 0;
      try {
        const launched = spawnSync(
          process.execPath,
          [
            bin,
            '/raw',
            'open',
            '--headless',
            '--port',
            portC,
            '--url',
            pageUrl,
          ],
          {
            cwd: scratchCwd,
            encoding: 'utf8',
            env: { ...process.env, OCTO_MACHINE_SESSION_DIR: machineSessions },
            timeout: 60000,
          }
        );
        assert.equal(launched.status, 0, launched.stderr);
        const sessionJsonC = JSON.parse(
          readFileSync(
            join(
              scratchCwd,
              '.octocode/octocode-browser-tools/tmp/browser-state',
              `cdp-session-${portC}.json`
            ),
            'utf8'
          )
        );
        chromePidC = sessionJsonC.pid;
        assert.ok(chromePidC > 0 && alive(chromePidC));

        // Delete the ENTIRE scratch workspace while Chrome is still alive!
        rmSync(scratchCwd, {
          recursive: true,
          force: true,
          maxRetries: 5,
          retryDelay: 50,
        });
        assert.ok(!existsSync(scratchCwd));
        assert.ok(alive(chromePidC));

        // Run cleanup from a completely different workspace; machine session backup verifies & stops it.
        const cleaned = spawnSync(
          process.execPath,
          [bin, '/raw', 'cleanup', '--port', portC],
          {
            cwd: otherCwd,
            encoding: 'utf8',
            env: { ...process.env, OCTO_MACHINE_SESSION_DIR: machineSessions },
            timeout: 30000,
          }
        );
        assert.equal(cleaned.status, 0, cleaned.stderr);
        const payload = JSON.parse(cleaned.stdout.trim().split('\n').at(-1));
        assert.equal(payload.status, 'CLEANED_UP');
        assert.equal(payload.pid, chromePidC);
        assert.ok(await waitForProcessExit(chromePidC, 6000));
      } finally {
        if (chromePidC && alive(chromePidC)) {
          try {
            process.kill(chromePidC, 'SIGKILL');
          } catch {
            // Already gone.
          }
        }
        rmSync(orphanRoot, { recursive: true, force: true });
      }
    } finally {
      web.kill('SIGKILL');
    }
  }
);
