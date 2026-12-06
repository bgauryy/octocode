// SNAPSHOT_FIND on a real headless Chrome: text and regex search print only matches under their path with
// context, refs equal the full snapshot's so `act {ref}` works at once, zero matches and invalid regex
// behave as specified, and paging reaches every match.
import { spawnPageServer } from '../fixtures/page-server.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join, resolve as resolvePath } from 'node:path';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';
const ITEMS = 40;
const items = Array.from(
  { length: ITEMS },
  (_, i) =>
    `<li><a href="#i${i}">Item ${i}</a> <button onclick="document.title='clicked-${i}'">Buy ${i}</button></li>`
).join('');
const page = `<!doctype html><title>start</title>
<nav aria-label="Site"><a href="#h">Home</a><a href="#a">About</a></nav>
<main><h1>Shop</h1><h2>Catalog</h2><ul>${items}</ul>
<form aria-label="Contact"><h2>Reach us</h2><label>Email <input name=email value="zed@example.com"></label>
<button>Send</button></form><p>Shipping takes quirkyword days.</p></main>`;

const portBase = 9400;
const withBrowser = async body => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-snap-find-'));
  const web = spawnPageServer(page);
  const webPort = await new Promise(resolve =>
    web.stdout.once('data', chunk => resolve(Number(chunk)))
  );
  const url = `http://127.0.0.1:${webPort}/`;
  const port = portBase + (process.pid % 20);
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
  const snap = options =>
    cli('run', {
      connection: { port },
      plan: { steps: [{ op: 'snapshot', options }] },
    });
  // A complete small page is inline; a paged one is read from the run's stdout log.
  const printed = r => {
    if (r.snapshot) return r.snapshot;
    const manifest = JSON.parse(readFileSync(join(cwd, r.evidence), 'utf8'));
    return readFileSync(resolvePath(cwd, manifest.logs.stdout), 'utf8');
  };
  try {
    assert.equal(cli('open', { port, headless: true, url }).ok, true);
    await body({ cli, port, snap, printed });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};

test(
  'find by text and regex, act on a returned ref, zero matches, invalid regex, paging',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ cli, port, snap, printed }) => {
      const full = snap({ SNAPSHOT_MAX: 300 });
      assert.equal(full.ok, true, full.raw);
      const refOf = (text, label) =>
        new RegExp(`\\[(e\\d+)\\] ${label}`).exec(text)?.[1];
      const buy7 = refOf(full.snapshot, 'button "Buy 7"');
      assert.ok(buy7, full.raw);

      // text: only matches, under their path, same refs as the full snapshot
      const byText = snap({ SNAPSHOT_FIND: 'buy 7' });
      assert.equal(byText.ok, true, byText.raw);
      assert.equal(refOf(byText.snapshot, 'button "Buy 7"'), buy7);
      assert.match(byText.snapshot, /in .*main.*Catalog/s);
      assert.doesNotMatch(byText.snapshot, /Item 30/);
      assert.doesNotMatch(byText.snapshot, /Buy 9"/);
      assert.ok(byText.snapshot.length < full.snapshot.length / 4);

      // act with the returned ref clicks that element
      const act = cli('run', {
        connection: { port },
        plan: { steps: [{ op: 'act', action: 'click', ref: buy7 }] },
      });
      assert.equal(act.ok, true, act.raw);
      const title = cli('run', {
        connection: { port },
        plan: { steps: [{ op: 'evaluate', expression: 'document.title' }] },
      });
      assert.match(title.raw, /clicked-7/);

      // regex, plus value and loose static text
      const byRegex = snap({ SNAPSHOT_FIND: '/^Buy [12]$/' });
      assert.equal(byRegex.ok, true, byRegex.raw);
      assert.deepEqual(
        [...byRegex.snapshot.matchAll(/» \[e\d+\] button "(Buy \d+)"/g)].map(
          m => m[1]
        ),
        ['Buy 1', 'Buy 2']
      );
      const byValue = snap({ SNAPSHOT_FIND: 'zed@example' });
      // a field's value is neither searched nor revealed
      assert.match(byValue.snapshot, /0 matches/);
      const email = snap({ SNAPSHOT_FIND: 'Email' });
      assert.doesNotMatch(email.raw, /zed@example/);
      const byStatic = snap({ SNAPSHOT_FIND: 'quirkyword' });
      assert.match(byStatic.snapshot, /» text ".*quirkyword.*" \(near e\d+\)/);

      // zero matches: not an error, names what was searched
      const none = snap({ SNAPSHOT_FIND: 'no-such-thing-anywhere' });
      assert.equal(none.ok, true, none.raw);
      assert.match(none.snapshot, /0 matches/);
      assert.match(none.snapshot, /no-such-thing-anywhere/);

      // invalid regex: refused with a clear error
      const bad = snap({ SNAPSHOT_FIND: '/(unclosed/' });
      assert.equal(bad.ok, false);
      assert.match(bad.raw, /not a valid regular expression/);

      // paging: every match reachable; the saved snapshot stays complete
      const seen = new Set();
      let total = 0;
      for (let p = 1; p <= 10; p++) {
        const r = snap({
          SNAPSHOT_FIND: 'Buy',
          SNAPSHOT_MAX: 15,
          SNAPSHOT_PAGE: p,
        });
        assert.equal(r.ok, true, r.raw);
        total = Number(/\[FIND\][^\n]*?: (\d+) matches/.exec(printed(r))?.[1]);
        for (const m of printed(r).matchAll(/» \[e\d+\] button "(Buy \d+)"/g))
          seen.add(m[1]);
        if (!/snapshot-query\.mjs.*"find"/.test(printed(r))) break;
        assert.ok(p < 3, 'no continuation past the last page');
      }
      assert.equal(total, ITEMS);
      assert.equal(seen.size, ITEMS);
    })
);
