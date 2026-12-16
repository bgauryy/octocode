// `open {remote}`: a second Chrome (B) stands in for a cloud provider; the bridge presents it on a local
// port, every tool works through that port, and the secret in the remote URL never leaves the process
// that received it (reply, argv, state dir, saved files).
import { spawnPageServer } from '../fixtures/page-server.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync, execFileSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';
const SECRET = 'sk-remote-secret-7f3a91';

const files = dir =>
  existsSync(dir)
    ? readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
        entry.isDirectory()
          ? files(join(dir, entry.name))
          : [join(dir, entry.name)]
      )
    : [];
const leaks = dir =>
  files(dir).filter(file => {
    // in.json is the test's own request file.
    if (file.endsWith('in.json')) return false;
    try {
      return (
        statSync(file).size < 5_000_000 && readFileSync(file).includes(SECRET)
      );
    } catch {
      return false;
    }
  });

async function withRemote(body) {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-remote-'));
  const web = spawnPageServer(
    '<!doctype html><title>Remote</title><h1>on B</h1>'
  );
  const webPort = await new Promise(resolve =>
    web.stdout.once('data', chunk => resolve(Number(chunk)))
  );
  const url = `http://127.0.0.1:${webPort}/`;
  const remotePort = await freePort();
  const port = await freePort();
  const run = (command, input) => {
    writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
    const r = spawnSync(
      process.execPath,
      [bin, '/cli', command, '--input', 'in.json', '--json'],
      { cwd, encoding: 'utf8' }
    );
    const raw = r.stdout + r.stderr;
    const parsed = JSON.parse(r.stdout || r.stderr);
    return { ...(parsed.structuredContent ?? parsed), raw };
  };
  // Chrome B is its own isolated browser, launched in its own workspace so cleanup of the bridge cannot touch it.
  const bCwd = mkdtempSync(join(tmpdir(), 'octo-remote-b-'));
  try {
    writeFileSync(
      join(bCwd, 'in.json'),
      JSON.stringify({ port: remotePort, headless: true })
    );
    const opened = spawnSync(
      process.execPath,
      [bin, '/cli', 'open', '--input', 'in.json', '--json'],
      { cwd: bCwd, encoding: 'utf8' }
    );
    assert.match(opened.stdout, /BROWSER_READY|"ok":true/, opened.stdout);
    const version = await (
      await fetch(`http://127.0.0.1:${remotePort}/json/version`)
    ).json();
    const wsRemote = `${version.webSocketDebuggerUrl}?apikey=${SECRET}`;
    const httpRemote = `http://127.0.0.1:${remotePort}/?apikey=${SECRET}`;
    await body({ run, cwd, port, remotePort, wsRemote, httpRemote, url });
  } finally {
    run('cleanup', { port });
    writeFileSync(join(bCwd, 'in.json'), JSON.stringify({ port: remotePort }));
    spawnSync(
      process.execPath,
      [bin, '/cli', 'cleanup', '--input', 'in.json', '--json'],
      { cwd: bCwd, encoding: 'utf8' }
    );
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
    rmSync(bCwd, { recursive: true, force: true });
  }
}

const psHasSecret = () =>
  execFileSync('ps', ['-axo', 'args']).toString().includes(SECRET);

test(
  'a remote browser is presented on a local port; reuse, replace and cleanup behave; the secret never leaks',
  { skip, timeout: 240000 },
  () =>
    withRemote(
      async ({ run, cwd, port, remotePort, wsRemote, httpRemote, url }) => {
        const first = run('open', {
          port,
          remote: wsRemote,
          acknowledge: true,
        });
        assert.equal(first.ok, true, first.raw);
        assert.equal(first.data.reused, false);
        assert.equal(
          first.data.remote,
          `ws://127.0.0.1:${remotePort}${new URL(wsRemote).pathname}`
        );
        assert.ok(!first.raw.includes(SECRET), 'reply shows the secret');
        assert.equal(psHasSecret(), false, 'argv shows the secret');

        // Tabs, run and cdp work against B through the bridge port.
        const nav = run('run', {
          connection: { port },
          plan: {
            steps: [
              { op: 'goto', url },
              {
                op: 'evaluate',
                expression: 'document.querySelector("h1").textContent',
              },
            ],
          },
        });
        assert.equal(nav.ok, true, nav.raw);
        assert.match(JSON.stringify(nav), /on B/);
        const tabs = run('tabs', { port });
        assert.ok(
          tabs.data.some(tab => tab.url.startsWith(url)),
          tabs.raw
        );
        // B itself holds that tab: it is the remote browser, not a local one.
        const bTabs = await (
          await fetch(`http://127.0.0.1:${remotePort}/json`)
        ).json();
        assert.ok(bTabs.some(tab => tab.url.startsWith(url)));

        // Browser.close is refused; the remote browser is not ours to close.
        const closed = run('cdp', {
          port,
          method: 'Browser.close',
          acknowledge: true,
        });
        assert.ok(!closed.raw.includes(SECRET));
        assert.equal(
          (await fetch(`http://127.0.0.1:${remotePort}/json/version`)).ok,
          true
        );

        // Same URL and port reuses the bridge; the http:// endpoint is a different URL and replaces it.
        const again = run('open', {
          port,
          remote: wsRemote,
          acknowledge: true,
        });
        assert.equal(again.data.reused, true, again.raw);
        assert.equal(again.data.wsUrl, first.data.wsUrl);
        const viaHttp = run('open', {
          port,
          remote: httpRemote,
          acknowledge: true,
        });
        assert.equal(viaHttp.ok, true, viaHttp.raw);
        assert.equal(viaHttp.data.reused, false);
        assert.notEqual(viaHttp.data.wsUrl, first.data.wsUrl);
        assert.ok(!viaHttp.raw.includes(SECRET));
        assert.ok(
          run('tabs', { port }).data.some(tab => tab.url.startsWith(url)),
          'tabs through the http-resolved bridge'
        );
        assert.equal(psHasSecret(), false);

        // Nothing on disk holds the secret: state dir, workspace and saved outputs.
        assert.deepEqual(leaks(cwd), [], 'workspace files hold the secret');
        assert.deepEqual(
          leaks(join(tmpdir(), 'octocode-browser-tools')),
          [],
          'saved outputs hold the secret'
        );

        // cleanup --dry-run reports wouldStopBridge without stopping it; cleanup stops the bridge only.
        const dryClean = run('cleanup', { port, dryRun: true });
        assert.equal(dryClean.ok, true, dryClean.raw);
        assert.equal(dryClean.data.status, 'CLEANUP_DRY_RUN');
        assert.equal(dryClean.data.wouldStopBridge, true);
        const rawDry = spawnSync(
          process.execPath,
          [
            bin,
            '/raw',
            'open',
            '--remote',
            `wss://user:${SECRET}@connect.example.test/session?apikey=${SECRET}`,
            '--acknowledge',
            '--dry-run',
          ],
          { cwd, encoding: 'utf8' }
        );
        assert.equal(rawDry.status, 0, rawDry.stderr);
        assert.ok(!(rawDry.stdout + rawDry.stderr).includes(SECRET));
        const cleaned = run('cleanup', { port });
        assert.equal(cleaned.ok, true, cleaned.raw);
        assert.ok(!cleaned.raw.includes(SECRET));
        await assert.rejects(fetch(`http://127.0.0.1:${port}/json/version`));
        assert.equal(
          (await fetch(`http://127.0.0.1:${remotePort}/json/version`)).ok,
          true,
          'remote browser keeps running'
        );
      }
    )
);

test(
  'a remote open that cannot connect fails without echoing the secret',
  { skip, timeout: 120000 },
  async () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-remote-bad-'));
    const dead = await freePort();
    const port = await freePort();
    writeFileSync(
      join(cwd, 'in.json'),
      JSON.stringify({
        port,
        remote: `ws://user:${SECRET}@127.0.0.1:${dead}/devtools/browser/x?apikey=${SECRET}`,
        acknowledge: true,
      })
    );
    try {
      const r = spawnSync(
        process.execPath,
        [bin, '/cli', 'open', '--input', 'in.json', '--json'],
        { cwd, encoding: 'utf8' }
      );
      assert.notEqual(r.status, 0);
      assert.ok(!(r.stdout + r.stderr).includes(SECRET));
      assert.deepEqual(leaks(cwd), []);
    } finally {
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
