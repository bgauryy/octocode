// Regression & capability suite for:
// 1. Locating and waiting on WAI-ARIA non-widget roles named by aria-label / aria-labelledby
//    (table, menu, listitem, region, dialog, navigation, status) without breaking bare-name interactive lookups.
// 2. Trusted right-click (`act` with `action: "rightclick"`) dispatching trusted `contextmenu` (`isTrusted === true`).
// 3. Function keys (`F1`–`F12`), `Shift+F10`, `ContextMenu`, and `Insert` in `press`.
import { spawnPageServer } from '../fixtures/page-server.mjs';
import { freePort } from '../fixtures/free-port.mjs';
import { buildKeyPressEvents } from '../../dist/engine/human-input.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { delimiter, join } from 'node:path';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const siteScript = join(import.meta.dirname, '../../benchmark/site.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...(process.env.PATH ?? '')
    .split(delimiter)
    .flatMap(dir =>
      ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
    ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const page = `<!doctype html>
<html>
<head><meta charset="utf-8"><title>Role Aria-Label & Right-Click</title></head>
<body>
  <nav aria-label="Settings">
    <a href="#security">Security</a>
  </nav>
  <section id="save-section" aria-label="Save board">
    <button type="button" id="save-btn" onclick="document.getElementById('sync-status').textContent='saved'">Save board</button>
  </section>
  <section class="column" aria-label="Backlog column">
    <ol>
      <li class="card" data-id="SEC-311" tabindex="0" aria-label="SEC-311 Rotate staging TLS cert, risk 75, assignee Unassigned">
        <strong>SEC-311</strong> Rotate staging TLS cert
      </li>
    </ol>
  </section>
  <div id="ctx" role="menu" aria-label="Card actions" hidden>
    <div role="menuitem" tabindex="-1" data-act="assign">Assign to ▸</div>
    <div role="menuitem" tabindex="-1" data-act="archive">Archive card</div>
  </div>
  <div id="ctx-sub" role="menu" aria-label="Assign to" hidden>
    <div role="menuitem" tabindex="-1" data-assignee="A. Rivera">A. Rivera</div>
  </div>
  <h2 id="dlg-title">Audit summary</h2>
  <div role="dialog" aria-labelledby="dlg-title"><p>Active dialog</p></div>
  <table aria-label="API keys">
    <thead><tr><th>Key</th><th>Integrations</th></tr></thead>
    <tbody><tr><td>key-legacy-2019</td><td>3</td></tr></tbody>
  </table>
  <p id="sync-status" role="status" aria-label="Sync status">idle</p>
  <p id="menu-trigger">none</p>
  <script>
    const ctx = document.getElementById('ctx');
    const sub = document.getElementById('ctx-sub');
    const card = document.querySelector('.card');
    const trigger = document.getElementById('menu-trigger');
    function openMenu(how) {
      ctx.hidden = false;
      sub.hidden = true;
      trigger.textContent = how;
    }
    card.addEventListener('contextmenu', e => {
      e.preventDefault();
      if (!e.isTrusted) { trigger.textContent = 'untrusted-contextmenu'; return; }
      openMenu('contextmenu:' + e.button);
    });
    card.addEventListener('keydown', e => {
      if (!e.isTrusted) { trigger.textContent = 'untrusted-key'; return; }
      if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
        e.preventDefault();
        openMenu('key:' + (e.shiftKey ? 'Shift+' : '') + e.key);
      }
    });
    ctx.querySelector('[data-act="assign"]').addEventListener('pointerenter', e => {
      if (e.isTrusted) sub.hidden = false;
    });
    sub.addEventListener('click', e => {
      const item = e.target.closest('[data-assignee]');
      if (!item || !e.isTrusted) return;
      ctx.hidden = true;
      sub.hidden = true;
      document.getElementById('sync-status').textContent = 'assigned:' + item.dataset.assignee;
    });
  </script>
</body>
</html>`;

test('buildKeyPressEvents encodes ContextMenu, F1-F12, Shift+F10, and Insert cleanly', () => {
  const ctxKey = buildKeyPressEvents('ContextMenu');
  assert.equal(ctxKey.length, 2);
  assert.equal(ctxKey[0].params.key, 'ContextMenu');
  assert.equal(ctxKey[0].params.code, 'ContextMenu');
  assert.equal(ctxKey[0].params.windowsVirtualKeyCode, 93);

  const shiftF10 = buildKeyPressEvents('Shift+F10');
  assert.equal(shiftF10.length, 4);
  assert.equal(shiftF10[0].params.key, 'Shift');
  assert.equal(shiftF10[1].params.key, 'F10');
  assert.equal(shiftF10[1].params.code, 'F10');
  assert.equal(shiftF10[1].params.windowsVirtualKeyCode, 121);
  assert.equal(shiftF10[1].params.modifiers, 8);

  for (const [fKey, vk] of [
    ['F1', 112],
    ['F5', 116],
    ['F12', 123],
    ['Insert', 45],
  ]) {
    const events = buildKeyPressEvents(fKey);
    assert.equal(events[0].params.key, fKey);
    assert.equal(events[0].params.windowsVirtualKeyCode, vk);
  }
});

test(
  'role+name finds aria-label tables, menus, listitems, regions, dialogs & statuses; rightclick and Shift+F10/ContextMenu open trusted menus',
  { skip, timeout: 180000 },
  async () => {
    const tmpBase = join(process.cwd(), '.octocode/tmp');
    mkdirSync(tmpBase, { recursive: true });
    const cwd = mkdtempSync(join(tmpBase, 'role-rightclick-'));
    const web = spawnPageServer(page);
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(Number(chunk)))
    );
    const port = await freePort();
    const runPlan = steps =>
      spawnSync(
        process.execPath,
        [bin, '/cli', 'run', '--input', '-', '--json'],
        {
          cwd,
          encoding: 'utf8',
          input: JSON.stringify({
            connection: { port },
            plan: { waitMs: 4000, steps },
          }),
        }
      );

    try {
      const opened = spawnSync(
        process.execPath,
        [bin, '/cli', 'open', '--input', '-', '--json'],
        {
          cwd,
          encoding: 'utf8',
          input: JSON.stringify({
            port,
            headless: true,
            url: `http://127.0.0.1:${webPort}/`,
          }),
        }
      );
      assert.equal(opened.status, 0, opened.stdout + opened.stderr);

      // 1. Wait on aria-label table, navigation, region, dialog, status, and bare-name button inside same-named section.
      const rolesCheck = runPlan([
        { op: 'wait', role: 'table', name: 'API keys' },
        { op: 'wait', role: 'navigation', name: 'Settings' },
        { op: 'wait', role: 'region', name: 'Backlog column' },
        { op: 'wait', role: 'dialog', name: 'Audit summary' },
        { op: 'wait', role: 'status', name: 'Sync status' },
        { op: 'act', action: 'click', name: 'Save board' },
        { op: 'wait', role: 'status', name: 'Sync status', value: 'saved' },
      ]);
      assert.equal(
        rolesCheck.status,
        0,
        `role+name lookup failed:\n${rolesCheck.stdout}\n${rolesCheck.stderr}`
      );

      // 2. Trusted rightclick on aria-label listitem opens hidden role="menu" aria-label="Card actions",
      //    hover opens submenu role="menu" aria-label="Assign to", click assigns card.
      const rightClickFlow = runPlan([
        {
          op: 'act',
          action: 'rightclick',
          role: 'listitem',
          name: 'SEC-311',
          exact: false,
        },
        { op: 'wait', role: 'menu', name: 'Card actions' },
        { op: 'act', action: 'hover', role: 'menuitem', name: 'Assign to ▸' },
        { op: 'wait', role: 'menu', name: 'Assign to' },
        { op: 'act', action: 'click', role: 'menuitem', name: 'A. Rivera' },
        {
          op: 'extract',
          selector: '#menu-trigger, #sync-status',
          fields: ['text'],
        },
      ]);
      assert.equal(
        rightClickFlow.status,
        0,
        `rightclick flow failed:\n${rightClickFlow.stdout}\n${rightClickFlow.stderr}`
      );
      assert.match(rightClickFlow.stdout, /contextmenu:2/);
      assert.match(rightClickFlow.stdout, /assigned:A\. Rivera/);

      // 3. Trusted press with Shift+F10 and ContextMenu also opens the trusted menu.
      const keyMenuFlow = runPlan([
        {
          op: 'act',
          action: 'press',
          role: 'listitem',
          name: 'SEC-311',
          exact: false,
          key: 'Shift+F10',
        },
        { op: 'wait', role: 'menu', name: 'Card actions' },
        {
          op: 'evaluate',
          expression:
            "document.getElementById('ctx').hidden = true; document.getElementById('menu-trigger').textContent",
        },
        {
          op: 'act',
          action: 'press',
          role: 'listitem',
          name: 'SEC-311',
          exact: false,
          key: 'ContextMenu',
        },
        { op: 'wait', role: 'menu', name: 'Card actions' },
        {
          op: 'extract',
          selector: '#menu-trigger',
          fields: ['text'],
        },
      ]);
      assert.equal(
        keyMenuFlow.status,
        0,
        `Shift+F10 / ContextMenu flow failed:\n${keyMenuFlow.stdout}\n${keyMenuFlow.stderr}`
      );
      assert.match(keyMenuFlow.stdout, /key:Shift\+F10/);
      assert.match(keyMenuFlow.stdout, /key:ContextMenu/);
    } finally {
      spawnSync(
        process.execPath,
        [bin, '/cli', 'cleanup', '--input', '-', '--json'],
        { cwd, input: JSON.stringify({ port }) }
      );
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);

test(
  'benchmark T9 (/t9/board) and T10 (/t10/settings/security) exact reproducers pass with zero untrusted events',
  { skip, timeout: 180000 },
  async () => {
    const tmpBase = join(process.cwd(), '.octocode/tmp');
    mkdirSync(tmpBase, { recursive: true });
    const cwd = mkdtempSync(join(tmpBase, 't9-t10-repro-'));
    const site = spawn(process.execPath, [siteScript], {
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    const siteInfo = await new Promise((resolve, reject) => {
      let buf = '';
      site.stdout.on('data', chunk => {
        buf += String(chunk);
        const nl = buf.indexOf('\n');
        if (nl >= 0) resolve(JSON.parse(buf.slice(0, nl)));
      });
      site.once('error', reject);
    });
    const port = await freePort();
    const runPlan = steps =>
      spawnSync(
        process.execPath,
        [bin, '/cli', 'run', '--input', '-', '--json'],
        {
          cwd,
          encoding: 'utf8',
          input: JSON.stringify({
            connection: { port },
            plan: { waitMs: 5000, steps },
          }),
        }
      );

    try {
      const opened = spawnSync(
        process.execPath,
        [bin, '/cli', 'open', '--input', '-', '--json'],
        {
          cwd,
          encoding: 'utf8',
          input: JSON.stringify({
            port,
            headless: true,
            url: `${siteInfo.url}/t10/settings/security`,
          }),
        }
      );
      assert.equal(opened.status, 0, opened.stdout + opened.stderr);

      // Exact T10 reproducer from user report: {"op":"wait","role":"table","name":"API keys"}
      const t10 = runPlan([
        { op: 'wait', role: 'table', name: 'API keys' },
        {
          op: 'extract',
          selector: 'table[aria-label="API keys"] tbody tr',
          fields: ['text'],
        },
      ]);
      assert.equal(t10.status, 0, `T10 failed:\n${t10.stdout}\n${t10.stderr}`);
      assert.match(t10.stdout, /key-legacy-2019/);

      // Exact T9 reproducer: rightclick card -> wait role="menu" name="Card actions" -> hover "Assign to ▸" -> wait role="menu" name="Assign to" -> click assignee
      const t9 = runPlan([
        { op: 'goto', url: `${siteInfo.url}/t9/board` },
        {
          op: 'act',
          action: 'rightclick',
          role: 'listitem',
          name: 'SEC-311',
          exact: false,
        },
        { op: 'wait', role: 'menu', name: 'Card actions' },
        { op: 'act', action: 'hover', role: 'menuitem', name: 'Assign to ▸' },
        { op: 'wait', role: 'menu', name: 'Assign to' },
        { op: 'act', action: 'click', role: 'menuitem', name: 'M. Okafor' },
        { op: 'extract', selector: '#announce, #untrusted', fields: ['text'] },
      ]);
      assert.equal(t9.status, 0, `T9 failed:\n${t9.stdout}\n${t9.stderr}`);
      assert.match(t9.stdout, /SEC-311 assigned to M\. Okafor/);
      assert.match(t9.stdout, /Synthetic input events ignored: 0/);
    } finally {
      spawnSync(
        process.execPath,
        [bin, '/cli', 'cleanup', '--input', '-', '--json'],
        { cwd, input: JSON.stringify({ port }) }
      );
      site.kill('SIGTERM');
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
