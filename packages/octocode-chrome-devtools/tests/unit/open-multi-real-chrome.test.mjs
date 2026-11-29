// Attach and the redirect guard against a real isolated headless
// Chrome (temporary workspace, loopback page server in a child process).
import { DIE_WITH_PARENT } from '../fixtures/die-with-parent.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const pkg = join(import.meta.dirname, '../..');
const bin = join(pkg, 'bin/octocode-chrome-devtools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const serverSource = `
require('node:http').createServer((req, res) => {
  const host = req.headers.host.split(':')[1];
  if (req.url === '/redirect') { res.writeHead(302, { location: 'http://localhost:' + host + '/final' }); return res.end(); }
  if (req.url === '/bounce') { res.writeHead(302, { location: 'http://localhost:' + host + '/bounce-back' }); return res.end(); }
  res.setHeader('content-type', 'text/html');
  if (req.url === '/bounce-back') return res.end('<!doctype html><script>location.replace("http://127.0.0.1:' + host + '/plain");</script>');
  if (req.url === '/embed-foreign') return res.end('<!doctype html><h1>EMBED</h1><iframe src="http://localhost:' + host + '/final"></iframe>');
  res.end('<!doctype html><title>' + req.url + '</title><h1>PAGE ' + req.url + '</h1>');
}).listen(0, '127.0.0.1', function () { console.log(this.address().port); });`;

test(
  'attach and the redirect guard work on real Chrome',
  { skip, timeout: 240000 },
  async () => {
    const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-open-multi-')));
    const web = spawn(
      process.execPath,
      [...DIE_WITH_PARENT, '-e', serverSource],
      {
        stdio: ['pipe', 'pipe', 'inherit'],
      }
    );
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(String(chunk).trim()))
    );
    const base = `http://127.0.0.1:${webPort}`;
    const port = await freePort();
    const engine = (...args) =>
      spawnSync(process.execPath, [bin, '/raw', ...args], {
        cwd,
        encoding: 'utf8',
        timeout: 120000,
      });
    const last = result => JSON.parse(result.stdout.trim().split('\n').pop());
    try {
      // Redirect leaving the list: the pre-check passes (same origin), the executor stops the step.
      const launched = last(
        engine('open', '--port', port, '--headless', '--allow-origin', base)
      );
      assert.equal(launched.status, 'BROWSER_READY');
      assert.deepEqual(launched.allowOrigins, [base]);
      const refusedUpFront = engine(
        'run',
        '--port',
        port,
        '--json',
        JSON.stringify({ steps: [{ op: 'goto', url: 'http://localhost:1/' }] })
      );
      assert.notEqual(refusedUpFront.status, 0);
      assert.match(
        refusedUpFront.stdout + refusedUpFront.stderr,
        /not allowed/
      );
      const foreignIframe = engine(
        'run',
        '--port',
        port,
        '--json',
        JSON.stringify({
          steps: [{ op: 'goto', url: `${base}/embed-foreign` }],
        })
      );
      assert.notEqual(foreignIframe.status, 0, foreignIframe.stdout);
      assert.match(
        foreignIframe.stdout + foreignIframe.stderr,
        /navigated outside the allowlist to http:\/\/localhost:/
      );
      const bounced = engine(
        'run',
        '--port',
        port,
        '--json',
        JSON.stringify({
          steps: [
            {
              op: 'goto',
              url: `${base}/bounce`,
              after: { text: 'PAGE /plain' },
            },
          ],
        })
      );
      assert.notEqual(bounced.status, 0, bounced.stdout);
      assert.match(
        bounced.stdout + bounced.stderr,
        /navigated outside the allowlist to http:\/\/localhost:/
      );
      const redirect = engine(
        'run',
        '--port',
        port,
        '--json',
        JSON.stringify({
          steps: [{ op: 'goto', url: `${base}/redirect` }],
        })
      );
      assert.notEqual(redirect.status, 0, redirect.stdout);
      assert.match(
        redirect.stdout + redirect.stderr,
        /navigated outside the allowlist to http:\/\/localhost:/
      );

      // The list can be changed on the reused browser.
      const widened = last(
        engine(
          'open',
          '--port',
          port,
          '--allow-origin',
          `${base},http://localhost:${webPort}`
        )
      );
      assert.equal(widened.reused, true);
      assert.equal(widened.allowOrigins.length, 2);

      const plain = last(
        engine('open', '--port', port, '--url', `${base}/plain`)
      );
      assert.ok(plain.targetId);

      // Attach: states the facts, never launches.
      const attached = last(
        engine('open', '--port', port, '--attach', '--acknowledge')
      );
      assert.equal(attached.attached, true);
      assert.match(attached.browserVersion, /Chrome/);
      assert.ok(attached.openTabCount >= 2);
      assert.ok(attached.openTabs.every(url => !url.includes('?')));
      assert.match(attached.profile, /isolated/);

      const cleanup = last(engine('cleanup', '--port', port));
      assert.equal(cleanup.status, 'CLEANED_UP');
    } finally {
      engine('cleanup', '--port', port);
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
