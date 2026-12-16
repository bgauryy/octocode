// Live Safari through the macOS safaridriver. Opens a visible Safari window, so it only runs on request:
// OCTOCODE_TEST_SAFARI=1 (also needs `safaridriver --enable` once, or Safari > Develop > Developer Settings > Allow Remote Automation).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve as resolvePath } from 'node:path';
import { spawnPageServer } from '../fixtures/page-server.mjs';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const skip =
  process.env.OCTOCODE_TEST_SAFARI !== '1' &&
  'set OCTOCODE_TEST_SAFARI=1 for live visible Safari';
const page = `<!doctype html><title>Safari Fixture</title><h1>Fixture</h1>
<label>Name <input id=name></label>
<button id=go onclick="document.getElementById('out').textContent='Hello '+document.getElementById('name').value">Greet</button>
<p id=out></p>
<ul><li class=i data-sku=a>One</li><li class=i data-sku=b>Two</li></ul>`;

test(
  'Safari opens visibly, drives a page and cleanup stops it',
  { skip, timeout: 280000 },
  async () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-safari-live-'));
    const web = spawnPageServer(page);
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(Number(chunk)))
    );
    const url = `http://127.0.0.1:${webPort}/`;
    const port = await freePort();
    const cli = (command, input) => {
      writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
      const r = spawnSync(
        process.execPath,
        [bin, '/cli', command, '--input', 'in.json', '--json'],
        { cwd, encoding: 'utf8' }
      );
      const parsed = JSON.parse(r.stdout || r.stderr);
      return {
        ...(parsed.structuredContent ?? parsed),
        raw: r.stdout + r.stderr,
      };
    };
    const run = steps => cli('run', { connection: { port }, plan: { steps } });
    try {
      const opened = cli('open', { browser: 'safari', port, url });
      assert.equal(opened.ok, true, opened.raw);
      assert.equal(opened.data.engine, 'safari');
      const shot = run([
        { op: 'goto', url, after: { text: 'Fixture' } },
        { op: 'snapshot' },
      ]);
      assert.equal(shot.ok, true, shot.raw);
      assert.match(shot.snapshot, /\[e\d+\] textbox "Name"/);
      const acted = run([
        {
          op: 'act',
          action: 'fill',
          role: 'textbox',
          name: 'Name',
          value: 'Ada',
        },
        {
          op: 'act',
          action: 'click',
          selector: '#go',
          after: { text: 'Hello Ada' },
        },
        { op: 'extract', selector: '.i', fields: ['text'] },
      ]);
      assert.equal(acted.ok, true, acted.raw);
      const captured = run([{ op: 'screenshot' }]);
      assert.equal(captured.ok, true, captured.raw);
      const file = captured.flow.steps
        .map(s => s.next?.query.file)
        .find(f => f?.endsWith('.png'));
      assert.ok(file && statSync(resolvePath(cwd, file)).size > 100);
      assert.equal(cli('tabs', { port }).data.targets[0].url, url);
      const cdp = cli('cdp', { method: 'Page.enable', connection: { port } });
      assert.equal(cdp.ok, false);
      assert.match(cdp.error, /needs Chrome/);
      const { hostPid, driverPid } = opened.data;
      assert.equal(cli('cleanup', { port }).ok, true);
      for (const pid of [hostPid, driverPid])
        assert.throws(() => process.kill(pid, 0), /ESRCH/);
    } finally {
      cli('cleanup', { port });
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
