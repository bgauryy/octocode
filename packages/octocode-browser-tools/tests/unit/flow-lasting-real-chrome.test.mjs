// Flows and locators whose effect or failure shapes the next call, on a real headless Chrome:
// virtual-clock gets a tab of its own, empty storage ends a dump cleanly, a name-only action
// picks the element its action can operate on, and a role miss names the role that holds the name.
import { spawnPageServer } from '../fixtures/page-server.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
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
const page = `<!doctype html><title>Lasting</title>
<h2>Email</h2><a href="#e">Email</a><label>Email <input name=email></label><button>Email</button>
<label>When <input type=date name=when></label><h3>When</h3>
<label>Plan <select name=plan><option>a</option><option>b</option></select></label><a href="#p">Plan</a>
<label><input type=checkbox name=terms> Terms</label><a href="#t">Terms</a>
<label>Age <input type=number name=age></label>`;

const withBrowser = async body => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-flow-lasting-'));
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
  const pageValue = expression =>
    cli('run', {
      connection: { port },
      plan: { steps: [{ op: 'evaluate', expression, timeoutMs: 3000 }] },
    });
  try {
    assert.equal(cli('open', { port, headless: true, url }).ok, true);
    await body({ cli, port, url, pageValue });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};
const timerFires = 'new Promise(r => setTimeout(() => r("fired"), 50))';

test(
  'virtual-clock runs in its own tab, so the working tab keeps real timers',
  { skip, timeout: 180000 },
  () =>
    withBrowser(async ({ cli, port, url, pageValue }) => {
      const pageTabs = () =>
        cli('tabs', { port })
          .data.filter(tab => tab.url === url)
          .map(tab => tab.id);
      const before = pageTabs();
      assert.equal(before.length, 1);
      const run = cli('flow', {
        action: 'run',
        name: 'virtual-clock',
        params: { url, budget: 1000 },
        connection: { port },
      });
      assert.equal(run.ok, true, run.raw);
      assert.deepEqual(pageTabs(), before, 'the flow closed the tab it opened');
      const timer = pageValue(timerFires);
      assert.equal(timer.ok, true, timer.raw);
      assert.equal(timer.flow.steps.at(-1).data.result, 'fired');
      const chosen = cli('flow', {
        action: 'run',
        name: 'virtual-clock',
        params: { url, budget: 1000 },
        connection: { port, target: before[0] },
      });
      assert.equal(chosen.ok, false);
      assert.match(chosen.error, /own tab/);
    })
);

test(
  'storage dumps end cleanly on an origin with nothing stored',
  { skip, timeout: 180000 },
  () =>
    withBrowser(async ({ cli, port, url }) => {
      const origin = url.replace(/\/$/, '');
      for (const name of ['indexeddb-dump', 'cache-storage-dump']) {
        const run = cli('flow', {
          action: 'run',
          name,
          params: { origin, acknowledge: true },
          connection: { port },
        });
        assert.equal(run.ok, true, `${name}: ${run.raw}`);
        assert.ok(run.flow.completedSteps < run.flow.requestedSteps, name);
      }
    })
);

test(
  'a name-only action picks the element it can operate on; a role miss names the holding role at once',
  { skip, timeout: 180000 },
  () =>
    withBrowser(async ({ cli, port, pageValue }) => {
      const act = (action, name, value) => ({ op: 'act', action, name, value });
      const run = cli('run', {
        connection: { port },
        plan: {
          steps: [
            act('fill', 'Email', 'a@b.c'),
            act('fill', 'When', '2001-02-03'),
            act('select', 'Plan', 'b'),
            act('check', 'Terms'),
            act('fill', 'Age', '7'),
          ],
        },
      });
      assert.equal(run.ok, true, run.raw);
      const values = pageValue(
        'JSON.stringify(Object.fromEntries([...document.querySelectorAll("input,select")].map(e => [e.name, e.type === "checkbox" ? e.checked : e.value])))'
      );
      assert.deepEqual(JSON.parse(values.flow.steps.at(-1).data.result), {
        email: 'a@b.c',
        when: '2001-02-03',
        plan: 'b',
        terms: true,
        age: '7',
      });
      const started = Date.now();
      const miss = cli('run', {
        connection: { port },
        plan: {
          steps: [
            {
              op: 'act',
              action: 'fill',
              role: 'textbox',
              name: 'Age',
              value: '8',
              timeoutMs: 20000,
            },
          ],
        },
      });
      assert.equal(miss.ok, false);
      assert.match(miss.error, /exists as spinbutton/);
      // The wrong-role miss does not wait out the 20 s step deadline.
      assert.ok(Date.now() - started < 20000, `${Date.now() - started} ms`);

      const dateStarted = Date.now();
      const dateMiss = cli('run', {
        connection: { port },
        plan: {
          steps: [
            {
              op: 'act',
              action: 'fill',
              role: 'textbox',
              name: 'When',
              value: '2026-01-01',
              timeoutMs: 20000,
            },
          ],
        },
      });
      assert.equal(dateMiss.ok, false);
      assert.match(dateMiss.error, /exists as Date/);
      assert.ok(Date.now() - dateStarted < 20000);
    })
);
