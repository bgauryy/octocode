// Capability & regression suite for:
// 1. Standalone `wait` tool: pure timer (`{ms}`) without Chrome + AbortSignal cancellation + `/cli wait`.
// 2. In-browser `wait` tool & `{op: "wait"}`: `role`+`name` (`aria-label`), `expression` (awaited JS predicate),
//    `loadState: "networkIdle"`, and combined condition + `ms`.
// 3. `evaluate` awaiting Promises by default (`awaitPromise: false` opt-out).
// 4. `act.holdMs` for trusted `0.8 s` press-and-hold (`click`) and `0.6 s` hover-and-hold (`hover`) (`isTrusted === true`).
// 5. `extract.fields` reading arbitrary HTML attributes (`title`, `data-sku`, `data-price`).
import { freePort } from '../fixtures/free-port.mjs';
import { chrome, closeChrome, spec } from '../../dist/runtime.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { delimiter, join, resolve } from 'node:path';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const repoTmp = resolve(import.meta.dirname, '../../../../.octocode/tmp');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...(process.env.PATH ?? '')
    .split(delimiter)
    .flatMap(dir =>
      ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
    ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

test('standalone wait {ms} pauses without Chrome, supports /cli, and cancels on abort', async () => {
  const t0 = Date.now();
  const reply = await chrome.wait({ ms: 120 });
  const elapsed = Date.now() - t0;
  assert.equal(reply.ok, true);
  assert.equal(reply.data.mode, 'timer');
  assert.equal(reply.data.waitedMs, 120);
  assert.ok(elapsed >= 105, `expected >=105ms, got ${elapsed}ms`);

  const cli = spawnSync(
    process.execPath,
    [bin, '/cli', 'wait', '--ms', '60', '--json'],
    {
      encoding: 'utf8',
      timeout: 10000,
    }
  );
  assert.equal(cli.status, 0, cli.stderr);
  assert.equal(JSON.parse(cli.stdout).structuredContent.data.waitedMs, 60);

  const controller = new AbortController();
  const waitCmd = spec.commands.find(c => c.name === 'wait');
  const pending = waitCmd.run({ ms: 5000 }, { signal: controller.signal });
  setTimeout(() => controller.abort(), 30);
  await assert.rejects(pending, err => err.name === 'AbortError');
});

test(
  'wait conditions, evaluate Promise awaiting, act.holdMs (press-and-hold + hover-and-hold), and extract HTML attributes work on real Chrome',
  { skip, timeout: 120000 },
  async () => {
    mkdirSync(repoTmp, { recursive: true });
    const cwd = mkdtempSync(join(repoTmp, 'wait-hold-eval-'));
    const previousCwd = process.cwd();
    const server = createServer((req, res) => {
      if (req.url === '/slow-api') {
        setTimeout(() => {
          res.writeHead(200, { 'content-type': 'application/json' });
          res.end(JSON.stringify({ slowDone: true }));
        }, 260);
        return;
      }
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(`<!doctype html>
<html>
<head><meta charset="utf-8"><title>Wait Hold Evaluate Extract</title></head>
<body>
  <div id="mount"></div>
  <button type="button" id="hold-btn">Press and hold 0.8s</button>
  <div id="hover-zone" role="button" tabindex="0" aria-label="Hover station" style="width:140px;height:48px;background:#eee">Hover 0.6s</div>
  <div id="hold-status">idle</div>
  <div id="hover-status">idle</div>
  <p id="copy-source">The vault passphrase is PELICAN today.</p>
  <div id="copy-status">idle</div>
  <article class="book" data-sku="P-03117" data-price="59.99">
    <h3><a href="/books/perfect-play" title="The Perfect Play">The Perfect P...</a></h3>
  </article>
  <div id="p-lang-btn" style="position:relative;width:160px;height:32px">
    <input type="checkbox" id="p-lang-btn-checkbox" style="opacity:0;position:absolute;inset:0;width:100%;height:100%;margin:0;z-index:2;cursor:pointer" />
    <label id="p-lang-btn-label" for="p-lang-btn-checkbox" style="display:flex;align-items:center;width:100%;height:100%">175 languages</label>
  </div>
  <script>
    window.__asyncReady = 'pending';
    window.__slowFetched = false;
    fetch('/slow-api').then(r => r.json()).then(() => { window.__slowFetched = true; });
    setTimeout(() => {
      document.getElementById('mount').innerHTML =
        '<table aria-label="Delayed Keys"><tbody><tr><td>KEY-99</td></tr></tbody></table>';
      window.__asyncReady = 'ready-42';
    }, 180);

    let downAt = 0;
    const holdBtn = document.getElementById('hold-btn');
    holdBtn.addEventListener('pointerdown', e => {
      if (!e.isTrusted) return;
      downAt = performance.now();
    });
    holdBtn.addEventListener('pointerup', e => {
      if (!e.isTrusted || !downAt) return;
      const held = Math.round(performance.now() - downAt);
      document.getElementById('hold-status').textContent =
        held >= 800 ? 'HOLD_PASS:' + held : 'HOLD_SHORT:' + held;
    });

    let hoverTimer = null;
    const hoverZone = document.getElementById('hover-zone');
    hoverZone.addEventListener('pointerenter', e => {
      if (!e.isTrusted) return;
      const started = performance.now();
      hoverTimer = setTimeout(() => {
        document.getElementById('hover-status').textContent =
          'HOVER_PASS:' + Math.round(performance.now() - started);
      }, 600);
    });
    hoverZone.addEventListener('pointerleave', () => {
      if (hoverTimer) clearTimeout(hoverTimer);
    });
    document.addEventListener('copy', e => {
      if (!e.isTrusted) return;
      const text = String(window.getSelection()).trim();
      document.getElementById('copy-status').textContent =
        text === 'PELICAN' ? 'COPY_PASS' : 'COPY_WRONG:' + text;
    });
  </script>
</body>
</html>`);
    });
    await new Promise(r => server.listen(0, '127.0.0.1', r));
    const base = `http://127.0.0.1:${server.address().port}`;
    const port = await freePort();
    process.chdir(cwd);
    try {
      await chrome.open({ port, headless: true, url: `${base}/` });

      // 1. Top-level wait on loadState: networkIdle + delayed aria-label role+name + expression + settle ms
      const waited = await chrome.wait({
        connection: { port },
        role: 'table',
        name: 'Delayed Keys',
        loadState: 'networkIdle',
        idleMs: 150,
        expression:
          'new Promise(r => setTimeout(() => r(window.__asyncReady === "ready-42" && window.__slowFetched === true), 30))',
        ms: 60,
      });
      assert.equal(waited.ok, true);
      assert.equal(waited.flow.steps[0].data.waitedMs, 60);

      // 2. evaluate awaits Promises by default across multiple steps (T15 regression check)
      const evalStart = Date.now();
      const evaluated = await chrome.run({
        connection: { port },
        plan: {
          steps: [
            {
              op: 'evaluate',
              expression:
                'new Promise(resolve => setTimeout(() => resolve("step-1"), 120))',
            },
            {
              op: 'evaluate',
              expression:
                'new Promise(resolve => setTimeout(() => resolve("step-2"), 120))',
            },
            {
              op: 'evaluate',
              expression:
                'new Promise(resolve => setTimeout(() => resolve("step-3"), 120))',
            },
          ],
        },
      });
      const evalElapsed = Date.now() - evalStart;
      assert.equal(evaluated.ok, true);
      assert.ok(
        evalElapsed >= 330,
        `expected >=330ms for 3x120ms awaited Promises, got ${evalElapsed}ms`
      );
      assert.deepEqual(
        evaluated.flow.steps.map(s => s.data.result),
        ['step-1', 'step-2', 'step-3']
      );

      // 2b. evaluate honors explicit step.timeoutMs above plan.commandMs (T17 90s Promise regression check)
      const longEval = await chrome.run({
        connection: { port },
        plan: {
          commandMs: 100,
          steps: [
            {
              op: 'evaluate',
              timeoutMs: 800,
              expression:
                'new Promise(resolve => setTimeout(() => resolve("long-eval-ok"), 250))',
            },
          ],
        },
      });
      assert.equal(longEval.ok, true);
      assert.equal(longEval.flow.steps[0].data.result, 'long-eval-ok');

      // 3. act.holdMs for 0.8s press-and-hold (click) and 0.6s hover-and-hold (hover), plus HTML attribute extraction
      const gestures = await chrome.run({
        connection: { port },
        plan: {
          steps: [
            {
              op: 'act',
              action: 'click',
              role: 'button',
              name: 'Press and hold 0.8s',
              holdMs: 860,
            },
            {
              op: 'act',
              action: 'hover',
              role: 'button',
              name: 'Hover station',
              holdMs: 660,
            },
            // Move pointer away after hover-hold completes to confirm hover timer already fired before leave
            {
              op: 'act',
              action: 'hover',
              role: 'button',
              name: 'Press and hold 0.8s',
            },
            // Select PELICAN and press Meta+c to verify trusted copy editing command (T15 station 7)
            {
              op: 'evaluate',
              expression: `(() => {
                const textNode = document.getElementById('copy-source').firstChild;
                const range = document.createRange();
                const start = textNode.textContent.indexOf('PELICAN');
                range.setStart(textNode, start);
                range.setEnd(textNode, start + 'PELICAN'.length);
                const sel = window.getSelection();
                sel.removeAllRanges();
                sel.addRange(range);
                return sel.toString();
              })()`,
            },
            {
              op: 'act',
              action: 'press',
              key: 'Meta+c',
            },
            {
              op: 'extract',
              selector: '#hold-status, #hover-status, #copy-status',
              fields: ['text'],
            },
            {
              op: 'extract',
              selector: 'article.book a',
              fields: ['text', 'title', 'href'],
            },
            {
              op: 'extract',
              selector: 'article.book',
              fields: ['data-sku', 'data-price'],
            },
          ],
        },
      });
      assert.equal(gestures.ok, true);
      const extractSteps = gestures.flow.steps.filter(s => s.op === 'extract');
      assert.equal(extractSteps.length, 3);
      const statuses = extractSteps[0].data.rows.map(r => r.value.text);
      assert.match(
        statuses[0],
        /^HOLD_PASS:/,
        `hold status was ${statuses[0]}`
      );
      assert.match(
        statuses[1],
        /^HOVER_PASS:/,
        `hover status was ${statuses[1]}`
      );
      assert.equal(statuses[2], 'COPY_PASS');
      assert.deepEqual(extractSteps[1].data.rows[0].value, {
        text: 'The Perfect P...',
        title: 'The Perfect Play',
        href: `${base}/books/perfect-play`,
      });
      assert.deepEqual(extractSteps[2].data.rows[0].value, {
        'data-sku': 'P-03117',
        'data-price': '59.99',
      });

      // 4. CSS checkbox-hack dropdown (<input opacity:0> overlaid on <label for="...">, T12 Wikipedia regression check)
      const labelToggle = await chrome.run({
        connection: { port },
        plan: {
          steps: [
            { op: 'act', action: 'click', selector: '#p-lang-btn-label' },
            {
              op: 'evaluate',
              expression:
                'document.getElementById("p-lang-btn-checkbox").checked',
            },
            { op: 'act', action: 'click', selector: '#p-lang-btn-checkbox' },
            {
              op: 'evaluate',
              expression:
                'document.getElementById("p-lang-btn-checkbox").checked',
            },
          ],
        },
      });
      assert.equal(labelToggle.ok, true);
      assert.deepEqual(
        labelToggle.flow.steps
          .filter(s => s.op === 'evaluate')
          .map(s => s.data.result),
        [true, false]
      );
    } finally {
      await chrome.cleanup({ port }).catch(() => {});
      closeChrome();
      process.chdir(previousCwd);
      server.close();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
