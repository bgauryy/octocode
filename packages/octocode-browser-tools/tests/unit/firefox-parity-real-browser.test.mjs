// Firefox WebDriver BiDi parity on a real headless Firefox (skipped when none is installed:
// set OCTOCODE_FIREFOX_PATH, or install Firefox in a standard location).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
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
import { join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';

const { tryFindFirefox } = await import(
  new URL('../../dist/engine/firefox/find-firefox.mjs', import.meta.url)
);
const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const skip =
  !tryFindFirefox() && 'no Firefox installed (set OCTOCODE_FIREFOX_PATH)';

const PAGE = `<!doctype html><title>Dev</title><h1>Dev page</h1>
<script>console.error('dev-boom'); fetch('/boom'); fetch('/ok');
setTimeout(() => { throw new Error('uncaught-x'); }, 10);</script>`;
const FORM = `<!doctype html><title>Form</title>
<input type=file id=up>
<button id=ask onclick="document.getElementById('out').textContent = String(prompt('Name?', 'd'))">Ask</button>
<button id=sure onclick="document.getElementById('out').textContent = String(confirm('Sure?'))">Sure</button>
<form id=f onsubmit="window.submitted = true; return false">
<input name=user value=ada><input name=pw type=password value="top-secret-pw">
<button id=send type=submit>Send</button></form>
<p id=out></p>`;
// Routes: /boom answers 500, /ok 200, /cookie echoes the Cookie header, /form is the form page.
const SERVER = `
const pages = JSON.parse(process.argv[1]);
require('node:http').createServer((req, res) => {
  if (req.url === '/boom') { res.statusCode = 500; res.setHeader('content-type', 'application/json'); return res.end('{"e":1}'); }
  if (req.url === '/ok') { res.setHeader('content-type', 'application/json'); return res.end('{"ok":true}'); }
  res.setHeader('content-type', req.url === '/cookie' ? 'text/plain' : 'text/html');
  if (req.url === '/cookie') return res.end(req.headers.cookie || 'none');
  res.end(req.url === '/form' ? pages.form : pages.page);
}).listen(0, '127.0.0.1', function () { console.log(this.address().port); });`;

const find = (dir, name) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      const hit = find(path, name);
      if (hit) return hit;
    } else if (entry.name === name) return path;
  }
  return undefined;
};

/** The newest browser-result.json under cwd: the plan's full rows, act data included. */
const lastResult = cwd => {
  const files = [];
  const walk = dir => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) walk(path);
      else if (entry.name === 'browser-result.json') files.push(path);
    }
  };
  walk(cwd);
  files.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  return JSON.parse(readFileSync(files[0], 'utf8'));
};

const withFirefox = async (body, { open = {} } = {}) => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-firefox-parity-'));
  const web = spawn(
    process.execPath,
    ['-e', SERVER, JSON.stringify({ page: PAGE, form: FORM })],
    { stdio: ['ignore', 'pipe', 'inherit'] }
  );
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
  const run = (steps, extra = {}, connection = {}) =>
    cli('run', {
      connection: { port, ...connection },
      plan: { steps, ...extra },
    });
  const opened = cli('open', {
    browser: 'firefox',
    port,
    url: `${url}form`,
    ...(typeof open === 'function' ? open(cwd) : open),
  });
  try {
    await body({ cli, run, port, url, cwd, opened });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};

test(
  'observe.network records requests, a 500 response, console errors and exceptions into a HAR',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ run, url, cwd, opened }) => {
      assert.equal(opened.ok, true, opened.raw);
      const observed = run([{ op: 'goto', url }], {
        observe: { network: true, afterMs: 400 },
      });
      assert.equal(observed.ok, true, observed.raw);
      const harFile = find(cwd, 'network.har');
      assert.ok(harFile, 'network.har written');
      const har = JSON.parse(readFileSync(harFile, 'utf8'));
      assert.equal(har.log.version, '1.2');
      const byUrl = path =>
        har.log.entries.find(e => e.request.url === `${url}${path}`);
      assert.ok(byUrl(''), 'page request recorded');
      assert.equal(byUrl('boom').response.status, 500);
      assert.equal(byUrl('ok').response.status, 200);
      assert.ok(statSync(harFile).mode & 0o600);
      assert.match(observed.raw, /HTTP_ERROR 500/);
      assert.match(observed.raw, /CONSOLE_ERROR dev-boom/);
      assert.match(observed.raw, /UNCAUGHT_EXCEPTION[^\n]*uncaught-x/);
      // downloads stay a Chrome feature.
      const downloads = run([{ op: 'goto', url }], {
        observe: { downloads: true },
      });
      assert.equal(downloads.ok, false);
      assert.match(downloads.error, /needs Chrome/);
    })
);

test(
  'routeFromHar replays recorded responses and aborts what the HAR lacks',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ run, url, cwd }) => {
      run([{ op: 'goto', url }], { observe: { network: true, afterMs: 300 } });
      const harFile = find(cwd, 'network.har');
      assert.ok(harFile);
      const replay = JSON.parse(readFileSync(harFile, 'utf8'));
      for (const entry of replay.log.entries)
        if (entry.request.url === `${url}ok`) {
          entry.response.status = 201;
          entry.response.content.text = '{"replayed":true}';
          entry.response.content.mimeType = 'application/json';
        }
      const replayFile = join(cwd, 'replay.har');
      writeFileSync(replayFile, JSON.stringify(replay));
      const routed = run(
        [
          { op: 'goto', url },
          {
            op: 'evaluate',
            expression:
              "fetch('/ok').then(r => r.status + ':' + r.url.split('/').pop())",
          },
          {
            op: 'evaluate',
            expression:
              "fetch('/missing').then(() => 'reached', () => 'aborted')",
          },
        ],
        {
          routeFromHar: {
            file: replayFile,
            urlPattern: `${url}*`,
            notFound: 'abort',
            acknowledge: true,
          },
        }
      );
      assert.equal(routed.ok, true, routed.raw);
      assert.equal(lastResult(cwd).steps[1].data.result, '201:ok');
      assert.equal(lastResult(cwd).steps[2].data.result, 'aborted');
      // The intercept is gone after the run: the next call reaches the network.
      const after = run([
        { op: 'goto', url: `${url}form` },
        { op: 'evaluate', expression: "fetch('/ok').then(r => r.status)" },
      ]);
      assert.equal(after.ok, true, after.raw);
      assert.equal(lastResult(cwd).steps[1].data.result, 200);
    })
);

test(
  'check dev-check reports console errors, 5xx, a screenshot and metrics on Firefox',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ cli, port, url, cwd }) => {
      const checked = cli('check', {
        recipe: 'dev-check',
        options: { DEV_URL: url },
        connection: { port },
      });
      assert.equal(checked.ok, true, checked.raw);
      const report = JSON.parse(
        readFileSync(find(cwd, 'dev-check.json'), 'utf8')
      );
      assert.equal(report.engine, 'firefox');
      assert.equal(report.ok, false);
      assert.ok(report.httpErrors >= 1);
      assert.ok(report.consoleErrors >= 1);
      assert.ok(report.uncaughtExceptions >= 1);
      assert.ok(statSync(report.screenshot).size > 100);
      assert.ok(existsSync(report.har));
      assert.equal(report.metrics.readyState, 'complete');
      assert.match(checked.raw, /HTTP_ERROR 500/);
      // page-screenshot and page-snapshot recipes run on Firefox too.
      for (const recipe of ['page-screenshot', 'page-snapshot']) {
        const out = cli('check', { recipe, connection: { port } });
        assert.equal(out.ok, true, `${recipe}: ${out.raw}`);
      }
      const refused = cli('check', {
        recipe: 'coverage',
        connection: { port },
      });
      assert.equal(refused.ok, false);
      assert.match(refused.error, /needs Chrome/);
    })
);

test(
  'open applies emulation and a storage-state cookie import before the first page',
  { skip, timeout: 280000 },
  async () => {
    const stateJson = JSON.stringify({
      cookies: [
        {
          name: 'sid',
          value: 'abc123',
          domain: '127.0.0.1',
          path: '/',
          expires: -1,
          httpOnly: true,
          secure: false,
          sameSite: 'Lax',
        },
      ],
      origins: [],
    });
    {
      await withFirefox(
        ({ cli, run, port, url, opened, cwd }) => {
          const stateFile = join(cwd, 'state.json');
          assert.equal(opened.ok, true, opened.raw);
          assert.equal(opened.data.cookies.imported, true);
          assert.equal(opened.data.cookies.count, 1);
          assert.deepEqual(opened.data.cookies.cookieNames, ['sid']);
          for (const key of ['viewport', 'userAgent', 'timezone'])
            assert.ok(opened.data.emulation.applied.includes(key), key);
          assert.ok(
            !opened.raw.includes('abc123'),
            'cookie value is not echoed'
          );
          const seen = run([
            { op: 'goto', url: `${url}cookie` },
            { op: 'evaluate', expression: 'document.body.innerText' },
            {
              op: 'evaluate',
              expression:
                "[navigator.userAgent, innerWidth, innerHeight, Intl.DateTimeFormat().resolvedOptions().timeZone].join('|')",
            },
          ]);
          assert.equal(seen.ok, true, seen.raw);
          assert.equal(lastResult(cwd).steps[1].data.result, 'sid=abc123');
          assert.equal(
            lastResult(cwd).steps[2].data.result,
            'ParityBot/1|500|400|Asia/Tokyo'
          );
          // Chrome-profile sources are refused with the Firefox way.
          const again = cli('open', {
            browser: 'firefox',
            port,
            cookies: { from: 'default', domains: ['127.0.0.1'] },
            acknowledge: true,
          });
          assert.equal(again.ok, false);
          assert.match(again.raw, /storageState/);
          const noConsent = cli('open', {
            browser: 'firefox',
            port,
            cookies: { from: { storageState: stateFile } },
          });
          assert.notEqual(noConsent.ok, true);
        },
        {
          open: cwd => {
            writeFileSync(join(cwd, 'state.json'), stateJson);
            return {
              cookies: { from: { storageState: join(cwd, 'state.json') } },
              emulation: {
                width: 500,
                height: 400,
                userAgent: 'ParityBot/1',
                timezone: 'Asia/Tokyo',
              },
              acknowledge: true,
            };
          },
        }
      );
    }
  }
);

test(
  'tabs open a private group, list, add and close it on Firefox',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ cli, run, port, url, cwd }) => {
      // A cookie in the default context must not reach a private group tab.
      assert.equal(
        run([
          { op: 'goto', url: `${url}cookie` },
          {
            op: 'evaluate',
            expression: "document.cookie = 'k=v'; document.cookie",
          },
        ]).ok,
        true
      );
      const opened = cli('tabs', {
        action: 'open',
        port,
        name: 'work',
        private: true,
        urls: [`${url}cookie`],
      });
      assert.equal(opened.ok, true, opened.raw);
      assert.equal(opened.data.group, 'work');
      assert.equal(opened.data.private, true);
      assert.equal(opened.data.tabs.length, 1);
      const inGroup = run(
        [{ op: 'evaluate', expression: 'document.body.innerText' }],
        {},
        { group: 'work' }
      );
      assert.equal(inGroup.ok, true, inGroup.raw);
      assert.equal(lastResult(cwd).steps[0].data.result, 'none');
      const added = cli('tabs', {
        action: 'add',
        port,
        name: 'work',
        urls: [`${url}form`],
      });
      assert.equal(added.ok, true, added.raw);
      const groups = cli('tabs', { action: 'groups', port });
      assert.equal(groups.ok, true, groups.raw);
      assert.equal(groups.data.groups[0].name, 'work');
      assert.equal(groups.data.groups[0].tabs.length, 2);
      const file = find(cwd, `firefox-groups-${port}.json`);
      assert.ok(file, 'group records persisted');
      assert.equal(statSync(file).mode & 0o777, 0o600);
      run(
        [{ op: 'evaluate', expression: 'location.pathname' }],
        {},
        { group: 'work', groupIndex: 1 }
      );
      assert.equal(lastResult(cwd).steps[0].data.result, '/form');
      const closed = cli('tabs', { action: 'close', port, name: 'work' });
      assert.equal(closed.ok, true, closed.raw);
      assert.equal(closed.data.closedTabs, 2);
      const empty = cli('tabs', { action: 'groups', port });
      assert.deepEqual(empty.data.groups, []);
    })
);

test(
  'act upload, dialog answers, preview and cache work on Firefox',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ run, cwd }) => {
      const file = join(cwd, 'upload.txt');
      writeFileSync(file, 'payload');
      const uploaded = run([
        { op: 'act', action: 'upload', selector: '#up', value: file },
        {
          op: 'evaluate',
          expression: "document.getElementById('up').files[0].name",
        },
      ]);
      assert.equal(uploaded.ok, true, uploaded.raw);
      assert.equal(lastResult(cwd).steps[0].data.done, 'uploaded');
      assert.equal(lastResult(cwd).steps.at(-1).data.result, 'upload.txt');

      // A prompt is answered with promptText; a confirm follows the plan-level dialog.
      const prompted = run([
        {
          op: 'act',
          action: 'click',
          selector: '#ask',
          dialog: { accept: true, promptText: 'OK' },
        },
        {
          op: 'evaluate',
          expression: "document.getElementById('out').textContent",
        },
      ]);
      assert.equal(prompted.ok, true, prompted.raw);
      assert.equal(lastResult(cwd).steps.at(-1).data.result, 'OK');
      const dialog = lastResult(cwd).steps[0].dialog;
      assert.equal(dialog.type, 'prompt');
      assert.equal(dialog.promptText, 'OK');
      run(
        [
          { op: 'act', action: 'click', selector: '#sure' },
          {
            op: 'evaluate',
            expression: "document.getElementById('out').textContent",
          },
        ],
        { dialog: 'accept' }
      );
      assert.equal(lastResult(cwd).steps.at(-1).data.result, 'true');
      run([
        { op: 'act', action: 'click', selector: '#sure' },
        {
          op: 'evaluate',
          expression: "document.getElementById('out').textContent",
        },
      ]);
      assert.equal(lastResult(cwd).steps.at(-1).data.result, 'false');

      // preview describes the form, masks the password and does not submit.
      const previewed = run([
        { op: 'act', action: 'click', selector: '#send', preview: true },
        { op: 'evaluate', expression: 'String(window.submitted)' },
      ]);
      assert.equal(previewed.ok, true, previewed.raw);
      const data = lastResult(cwd).steps[0].data;
      assert.equal(data.done, 'previewed');
      assert.equal(data.preview.tag, 'button');
      assert.equal(data.preview.name, 'Send');
      const fields = Object.fromEntries(
        data.preview.formFields.map(f => [f.name, f.value])
      );
      assert.equal(fields.pw, '[REDACTED]');
      assert.equal(fields.user, 'ada');
      assert.ok(!previewed.raw.includes('top-secret-pw'));
      assert.equal(lastResult(cwd).steps.at(-1).data.result, 'undefined');

      // cache: the first labelled step records the locator, the next heals through it.
      const first = run([
        {
          op: 'act',
          action: 'click',
          role: 'button',
          name: 'Sure?',
          cache: 'x',
        },
      ]);
      assert.notEqual(first.ok, true, 'no such button name');
      const remember = run([
        { op: 'act', action: 'click', selector: '#sure', cache: 'sure' },
      ]);
      assert.equal(remember.ok, true, remember.raw);
      const healed = run([
        { op: 'act', action: 'click', selector: '#gone', cache: 'sure' },
        {
          op: 'evaluate',
          expression: "document.getElementById('out').textContent",
        },
      ]);
      assert.equal(healed.ok, true, healed.raw);
      assert.deepEqual(lastResult(cwd).steps[0].data.healed, {
        cache: 'sure',
        via: 'selector',
      });
      assert.ok(
        existsSync(
          join(cwd, '.octocode/octocode-browser-tools/action-cache.json')
        )
      );
    })
);

test(
  'flow runs Firefox extension and storage-state flows and refuses CDP-only flows',
  { skip, timeout: 280000 },
  () =>
    withFirefox(({ cli, port, url, cwd }) => {
      const listed = cli('flow', { action: 'list', connection: { port } });
      assert.equal(listed.ok, true, listed.raw);
      cli('run', {
        connection: { port },
        plan: { steps: [{ op: 'goto', url }] },
      });
      const stored = cli('flow', {
        action: 'run',
        name: 'save-storage-state',
        params: { acknowledge: true },
        connection: { port },
      });
      assert.equal(stored.ok, true, stored.raw);
      const stateFile = find(cwd, 'storage-state.json');
      assert.ok(stateFile, 'storage-state.json saved');
      assert.equal(statSync(stateFile).mode & 0o777, 0o600);
      assert.ok(
        Array.isArray(JSON.parse(readFileSync(stateFile, 'utf8')).cookies)
      );
      const pwa = cli('flow', {
        action: 'run',
        name: 'virtual-clock',
        params: { url, budget: 1000 },
        connection: { port },
      });
      assert.equal(pwa.ok, false);
      assert.match(pwa.raw, /needs Chrome/);
      assert.match(pwa.raw, /WebDriver BiDi/);
    })
);
