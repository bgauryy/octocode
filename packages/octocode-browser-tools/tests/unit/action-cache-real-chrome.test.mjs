// A cached act step finds its element again after the page changes, on a real headless Chrome.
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
const page = `<!doctype html><title>Cache</title><script>window.hits = [];</script><body></body>`;
const STEP_TIMEOUT_MS = 20000;

const withBrowser = async body => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-action-cache-'));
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
  const evaluate = expression =>
    cli('run', {
      connection: { port },
      plan: { steps: [{ op: 'evaluate', expression, timeoutMs: 5000 }] },
    });
  // Replaces the page body; every button reports its marker into window.hits when clicked.
  const setBody = async html => {
    const r = evaluate(
      `document.body.innerHTML = ${JSON.stringify(html)}; true`
    );
    assert.equal(r.ok, true, r.raw);
  };
  const hits = () => {
    const r = evaluate('JSON.stringify(window.hits)');
    assert.equal(r.ok, true, r.raw);
    return JSON.parse(r.flow.steps.at(-1).data.result);
  };
  const act = (step, plan = {}) => {
    const started = Date.now();
    const run = cli('run', {
      connection: { port },
      plan: {
        ...plan,
        steps: [{ op: 'act', timeoutMs: STEP_TIMEOUT_MS, ...step }],
      },
    });
    const detail = run.files?.length
      ? JSON.parse(readFileSync(join(cwd, run.files.at(-1)), 'utf8'))
      : {};
    return { run, detail, ms: Date.now() - started };
  };
  const cacheFile = join(
    cwd,
    '.octocode',
    'octocode-browser-tools',
    'action-cache.json'
  );
  const entry = label => {
    const origins = JSON.parse(readFileSync(cacheFile, 'utf8')).origins;
    return Object.values(origins)[0]?.[label];
  };
  try {
    assert.equal(cli('open', { port, headless: true, url }).ok, true);
    await body({ act, setBody, hits, entry, cacheFile, url });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};
const btn = (attrs, label, marker) =>
  `<button ${attrs} onclick="hits.push('${marker}')">${label}</button>`;

test(
  'a cached step recovers through the remembered selector, then role+name, and is stored without values',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ act, setBody, hits, entry, cacheFile, url }) => {
      // Run 1: recorded from the element used, no typed value kept.
      await setBody(`${btn('id=go', 'Go', 'v1')}<input id=who aria-label=Who>`);
      const first = act({
        action: 'click',
        role: 'button',
        name: 'Go',
        cache: 'go',
      });
      assert.equal(first.run.ok, true, first.run.raw);
      assert.equal(first.detail.healed, undefined);
      assert.deepEqual(hits(), ['v1']);
      assert.deepEqual(
        { ...entry('go'), updatedAt: undefined },
        {
          selector: '#go',
          role: 'button',
          name: 'Go',
          tag: 'button',
          updatedAt: undefined,
        }
      );
      const secret = 'hunter2-secret-value';
      const typed = act({
        action: 'fill',
        role: 'textbox',
        name: 'Who',
        value: secret,
        cache: 'who',
      });
      assert.equal(typed.run.ok, true, typed.run.raw);
      assert.ok(entry('who'));
      assert.equal(readFileSync(cacheFile, 'utf8').includes(secret), false);
      assert.equal(typed.run.raw.includes(secret), false);

      // Run 2: the name changes, the id stays: the old role+name still clicks via the selector.
      await setBody(btn('id=go', 'Continue', 'v2'));
      const second = act({
        action: 'click',
        role: 'button',
        name: 'Go',
        cache: 'go',
      });
      assert.equal(second.run.ok, true, second.run.raw);
      assert.deepEqual(second.detail.healed, { cache: 'go', via: 'selector' });
      assert.deepEqual(second.run.flow.steps[0]?.healed, {
        cache: 'go',
        via: 'selector',
      });
      assert.ok(
        second.run.warnings?.some(w => w.startsWith('[HEALED]')),
        'reply warnings include [HEALED]'
      );
      assert.deepEqual(hits(), ['v1', 'v2']);
      assert.equal(entry('go').name, 'Continue');
      assert.ok(
        second.ms < STEP_TIMEOUT_MS / 2,
        `recovery took ${second.ms} ms of a ${STEP_TIMEOUT_MS} ms step`
      );
      console.log(`# heal via selector: ${second.ms} ms wall, CLI included`);

      // Run 3: id and structure change, the remembered name stays: role+name finds it.
      await setBody(`<div>${btn('class=x', 'Continue', 'v3')}</div>`);
      const third = act({
        action: 'click',
        role: 'button',
        name: 'Go',
        cache: 'go',
      });
      assert.equal(third.run.ok, true, third.run.raw);
      assert.deepEqual(third.detail.healed, { cache: 'go', via: 'role+name' });
      assert.deepEqual(hits().at(-1), 'v3');
      assert.notEqual(entry('go').selector, '#go');
      console.log(`# heal via role+name: ${third.ms} ms wall, CLI included`);

      // A cache-only step uses the entry directly (the rewritten structural selector).
      const only = act({ action: 'click', cache: 'go' });
      assert.equal(only.run.ok, true, only.run.raw);
      assert.equal(only.detail.healed, undefined);
      assert.deepEqual(hits().at(-1), 'v3');
      assert.equal(hits().length, 4);

      // Cache-only with no entry fails at once and names label and origin.
      const none = act({ action: 'click', cache: 'never-recorded' });
      assert.equal(none.run.ok, false);
      assert.match(none.run.raw, /never-recorded/);
      assert.ok(none.run.raw.includes(new URL(url).origin), none.run.raw);
      assert.ok(none.ms < STEP_TIMEOUT_MS / 2, `fail-fast took ${none.ms} ms`);
      assert.equal(hits().length, 4);
    })
);

test(
  'an ambiguous remembered selector is not used, and an invalid label is refused',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ act, setBody, hits, entry }) => {
      await setBody(btn('data-testid=t', 'Send', 'a'));
      assert.equal(
        act({ action: 'click', role: 'button', name: 'Send', cache: 'amb' }).run
          .ok,
        true
      );
      assert.equal(entry('amb').selector, '[data-testid="t"]');
      await setBody(
        btn('data-testid=t', 'One', 'x') + btn('data-testid=t', 'Two', 'y')
      );
      const refused = act({
        action: 'click',
        role: 'button',
        name: 'Send',
        cache: 'amb',
        timeoutMs: 3000,
      });
      assert.equal(refused.run.ok, false);
      assert.deepEqual(hits(), ['a']);

      const bad = act({ action: 'click', name: 'One', cache: '../x' });
      assert.notEqual(bad.run.ok, true);
      assert.match(bad.run.raw, /cache/);
      assert.deepEqual(hits(), ['a']);
    })
);

test(
  'a remembered selector that now names another kind of element is not acted on, and a corrupt store does not stop the step',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ act, setBody, hits, entry, cacheFile }) => {
      await setBody(btn('data-testid=act', 'Delete', 'delete'));
      const first = act({
        action: 'click',
        role: 'button',
        name: 'Delete',
        cache: 'del',
      });
      assert.equal(first.run.ok, true, first.run.raw);
      const remembered = entry('del').selector;
      assert.equal(remembered, '[data-testid="act"]');
      assert.deepEqual(hits(), ['delete']);

      // The same selector now holds a link: same position, other tag and role.
      await setBody(
        `<a data-testid=act href="#x" onclick="hits.push('link')">Cancel</a>`
      );
      const refused = act({
        action: 'click',
        role: 'button',
        name: 'Delete',
        cache: 'del',
        timeoutMs: 3000,
      });
      assert.equal(refused.run.ok, false);
      assert.deepEqual(hits(), ['delete']);
      const cacheOnly = act({ action: 'click', cache: 'del', timeoutMs: 3000 });
      assert.equal(cacheOnly.run.ok, false);
      assert.deepEqual(hits(), ['delete']);

      // An unreadable store is treated as empty: the step's own target still runs.
      writeFileSync(cacheFile, '{not json');
      await setBody(btn('id=ok', 'Save', 'save'));
      const run = act({
        action: 'click',
        role: 'button',
        name: 'Save',
        cache: 'save',
      });
      assert.equal(run.run.ok, true, run.run.raw);
      assert.deepEqual(hits(), ['delete', 'save']);
      assert.equal(entry('save').selector, '#ok');
    })
);
