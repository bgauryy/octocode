// Firefox over WebDriver BiDi on a real headless Firefox (skipped when none is installed:
// set OCTOCODE_FIREFOX_PATH to the executable, or install Firefox in a standard location).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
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
import { join, resolve as resolvePath } from 'node:path';
import { spawnPageServer } from '../fixtures/page-server.mjs';
import { freePort } from '../fixtures/free-port.mjs';

const { tryFindFirefox } = await import(
  new URL('../../dist/engine/firefox/find-firefox.mjs', import.meta.url)
);
const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const skip =
  !tryFindFirefox() && 'no Firefox installed (set OCTOCODE_FIREFOX_PATH)';
const page = `<!doctype html><title>FF Fixture</title><h1>Fixture</h1>
<label>Name <input id=name></label>
<label>Secret <input id=pw type=password value="top-secret-pw"></label>
<button id=go onclick="document.getElementById('out').textContent='Hello '+document.getElementById('name').value">Greet</button>
<p id=out></p>
<select aria-label=Color><option value=r>Red</option><option value=b>Blue</option></select>
<label><input type=checkbox id=t> Terms</label>
<ul><li class=i data-sku=a>One</li><li class=i data-sku=b>Two</li></ul>`;

const withFirefox = async body => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-firefox-'));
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
      {
        cwd,
        encoding: 'utf8',
      }
    );
    const parsed = JSON.parse(r.stdout || r.stderr);
    return {
      ...(parsed.structuredContent ?? parsed),
      raw: r.stdout + r.stderr,
    };
  };
  const run = (steps, extra = {}) =>
    cli('run', { connection: { port }, plan: { steps, ...extra } });
  try {
    const opened = cli('open', { browser: 'firefox', port, url });
    assert.equal(opened.ok, true, opened.raw);
    await body({ cli, run, port, url, cwd, opened });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};

test(
  'Firefox opens headless, drives a page by ref, role+name and selector, and cleanup stops it',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ cli, run, port, url, cwd, opened }) => {
      assert.equal(opened.data.engine, 'firefox');
      const profile = resolvePath(cwd, opened.data.profileDir);
      assert.ok(existsSync(profile), 'isolated profile exists while open');
      const session = JSON.parse(
        readFileSync(resolvePath(cwd, opened.data.sessionFile), 'utf8')
      );
      assert.equal(session.browser, 'firefox');

      // goto + snapshot, then act by the snapshot's refs.
      const shot = run([
        { op: 'goto', url, after: { text: 'Fixture' } },
        { op: 'snapshot' },
      ]);
      assert.equal(shot.ok, true, shot.raw);
      assert.match(shot.snapshot, /\[e\d+\] textbox "Name"/);
      assert.ok(
        !shot.raw.includes('top-secret-pw'),
        'password value never appears in snapshot'
      );
      const found = run([
        { op: 'snapshot', options: { SNAPSHOT_FIND: 'Greet' } },
      ]);
      assert.equal(found.ok, true, found.raw);
      assert.match(found.snapshot, /» \[e\d+\] button "Greet"/);
      const ref = name =>
        /\[(e\d+)\] [a-z]+ "/.exec(
          shot.snapshot.split('\n').find(l => l.includes(`"${name}"`))
        )[1];
      const byRef = run([
        { op: 'act', action: 'fill', ref: ref('Name'), value: 'Ada' },
        {
          op: 'act',
          action: 'click',
          ref: ref('Greet'),
          after: { text: 'Hello Ada' },
        },
      ]);
      assert.equal(byRef.ok, true, byRef.raw);

      // role+name and selector, plus the other input kinds.
      const mixed = run([
        {
          op: 'act',
          action: 'fill',
          role: 'textbox',
          name: 'Name',
          value: 'Grace',
        },
        {
          op: 'act',
          action: 'click',
          selector: '#go',
          after: { text: 'Hello Grace' },
        },
        { op: 'act', action: 'select', selector: 'select', value: 'Blue' },
        { op: 'act', action: 'check', role: 'checkbox', name: 'Terms' },
        {
          op: 'evaluate',
          expression:
            "document.querySelector('select').value + ':' + document.getElementById('t').checked",
        },
      ]);
      assert.equal(mixed.ok, true, mixed.raw);
      assert.equal(mixed.flow.steps.at(-1).data.result, 'b:true');

      // extract rows from the page.
      const rows = run([
        { op: 'extract', selector: '.i', fields: ['text', 'data-sku'] },
      ]);
      assert.equal(rows.ok, true, rows.raw);
      assert.deepEqual(
        rows.flow.steps[0].data.rows.map(r => r.value),
        [
          { text: 'One', 'data-sku': 'a' },
          { text: 'Two', 'data-sku': 'b' },
        ]
      );

      // screenshot and pdf files are written and non-empty.
      const captured = run([{ op: 'screenshot' }, { op: 'pdf' }]);
      assert.equal(captured.ok, true, captured.raw);
      for (const suffix of ['.jpg', '.pdf']) {
        const file = captured.flow.steps
          .map(s => s.next?.query.file)
          .find(f => f?.endsWith(suffix));
        assert.ok(file && statSync(resolvePath(cwd, file)).size > 100, suffix);
      }

      // wait on text, and a wait that cannot succeed fails the plan at that step.
      assert.equal(run([{ op: 'wait', text: 'Hello Grace' }]).ok, true);
      const timeout = run([
        { op: 'wait', text: 'never on this page', timeoutMs: 700 },
      ]);
      assert.equal(timeout.ok, false);
      assert.match(timeout.error, /WAIT_TIMEOUT/);

      // tabs lists Firefox browsing contexts.
      const tabs = cli('tabs', { port });
      assert.equal(tabs.ok, true, tabs.raw);
      assert.equal(tabs.data.targets[0].url, url);

      // Everything CDP fails at once, never fakes a result.
      const cdp = cli('cdp', {
        method: 'Page.getNavigationHistory',
        connection: { port },
      });
      assert.equal(cdp.ok, false);
      assert.match(cdp.error, /needs Chrome/);
      const cdpStep = run([{ op: 'cdp', method: 'Page.enable' }]);
      assert.equal(cdpStep.ok, false);
      assert.match(cdpStep.error, /needs Chrome/);
      assert.equal(
        cli('check', { recipe: 'coverage', connection: { port } }).ok,
        false
      );

      // cleanup stops the browser and removes the profile.
      const pid = session.pid;
      const firefoxPid = session.firefoxPid;
      const cleaned = cli('cleanup', { port });
      assert.equal(cleaned.ok, true, cleaned.raw);
      assert.equal(existsSync(profile), false, 'profile removed');
      assert.equal(
        existsSync(resolvePath(cwd, opened.data.sessionFile)),
        false
      );
      for (const p of [pid, firefoxPid])
        assert.throws(
          () => process.kill(p, 0),
          /ESRCH/,
          `process ${p} stopped`
        );
      assert.deepEqual(
        readdirSync(
          join(cwd, '.octocode/octocode-browser-tools/tmp/browser-state')
        ).filter(n => n.includes('firefox')),
        []
      );
    })
);
