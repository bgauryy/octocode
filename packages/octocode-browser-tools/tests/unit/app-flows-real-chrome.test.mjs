// Extension flows on a real headless Chrome: install, list, action, reload, uninstall, and the
// acknowledge refusal. A fixture MV3 extension is written to a temp dir by the test.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';
import { spawnPageServer } from '../fixtures/page-server.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const manifest = {
  manifest_version: 3,
  name: 'Octo Fixture',
  version: '1.0',
  background: { service_worker: 'sw.js' },
  permissions: ['storage'],
  action: { default_title: 'Fixture' },
};
// Each click bumps a counter kept in chrome.storage and opens a tab that names the new count.
const worker = `chrome.action.onClicked.addListener(async () => {
  const { n = 0 } = await chrome.storage.local.get('n');
  await chrome.storage.local.set({ n: n + 1 });
  await chrome.tabs.create({ url: 'about:blank#clicked-' + (n + 1), active: false });
});`;

const withBrowser = async body => {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-app-flows-')));
  const extDir = realpathSync(mkdtempSync(join(tmpdir(), 'octo-ext-')));
  writeFileSync(join(extDir, 'manifest.json'), JSON.stringify(manifest));
  writeFileSync(join(extDir, 'sw.js'), worker);
  const web = spawnPageServer('<!doctype html><title>Host</title>');
  const webPort = await new Promise(resolve =>
    web.stdout.once('data', chunk => resolve(Number(chunk)))
  );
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
  // The action test opens a second tab, so every later run names the host tab.
  const hostTab = () =>
    cli('tabs', { port }).data.find(tab => tab.url.includes(`:${webPort}/`))
      ?.id;
  const flow = (name, params) =>
    cli('flow', {
      action: 'run',
      name,
      params,
      connection: { port, target: hostTab() },
    });
  const stepData = result => result.flow.steps.at(-1).data;
  const listed = () => {
    const result = flow('extension-list', {});
    assert.equal(result.ok, true, result.raw);
    return stepData(result).extensions;
  };
  try {
    assert.equal(
      cli('open', {
        port,
        headless: true,
        url: `http://127.0.0.1:${webPort}/`,
      }).ok,
      true
    );
    await body({ cli, flow, listed, stepData, port, extDir, webPort });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
    rmSync(extDir, { recursive: true, force: true });
  }
};

test(
  'extension flows install, list, trigger, reload and uninstall an unpacked extension',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ cli, flow, listed, stepData, port, extDir }) => {
      assert.deepEqual(listed(), []);

      const installed = flow('extension-install', {
        path: extDir,
        acknowledge: true,
      });
      assert.equal(installed.ok, true, installed.raw);
      const { id } = stepData(installed);
      assert.match(id, /^[a-p]{32}$/);
      const [entry] = listed();
      assert.equal(entry.id, id);
      assert.equal(entry.path, extDir);
      assert.equal(entry.enabled, true);

      // The highest count named by a tab the action opened; 0 before any click.
      const clicks = () => {
        const result = cli('tabs', { port });
        assert.equal(result.ok, true, result.raw);
        return Math.max(
          0,
          ...result.data.map(tab =>
            Number(/#clicked-(\d+)$/.exec(tab.url)?.[1] ?? 0)
          )
        );
      };
      const click = () => {
        const tabTargets = cli('cdp', {
          connection: { port },
          method: 'Target.getTargets',
          scope: 'browser',
          params: { filter: [{ type: 'tab' }] },
        });
        assert.equal(tabTargets.ok, true, tabTargets.raw);
        const tab = (
          stepData(tabTargets).targetInfos ?? stepData(tabTargets).rows
        ).find(info => info.embedderData?.tabActive)?.targetId;
        assert.ok(tab, 'an active tab exists');
        const action = flow('extension-action', { id, tab, acknowledge: true });
        assert.equal(action.ok, true, action.raw);
      };
      assert.equal(clicks(), 0);
      click();
      assert.equal(clicks(), 1, 'the action listener opened its tab');

      // A new manifest version loads in place: same id, one entry, storage kept.
      writeFileSync(
        join(extDir, 'manifest.json'),
        JSON.stringify({ ...manifest, version: '2.0' })
      );
      const reloaded = flow('extension-reload', {
        path: extDir,
        acknowledge: true,
      });
      assert.equal(reloaded.ok, true, reloaded.raw);
      assert.equal(stepData(reloaded).id, id, 'the same path keeps its id');
      assert.deepEqual(
        listed().map(item => [item.id, item.version]),
        [[id, '2.0']]
      );
      click();
      assert.equal(clicks(), 2, 'the counter in chrome.storage survived');

      // A broken manifest fails the reload and leaves the loaded extension in place.
      writeFileSync(join(extDir, 'manifest.json'), '{ not json');
      const broken = flow('extension-reload', {
        path: extDir,
        acknowledge: true,
      });
      assert.equal(broken.ok, false, broken.raw);
      assert.deepEqual(
        listed().map(item => [item.id, item.version]),
        [[id, '2.0']]
      );
      click();
      assert.equal(
        clicks(),
        3,
        'storage and listener are intact after the failed reload'
      );

      const removed = flow('extension-uninstall', { id, acknowledge: true });
      assert.equal(removed.ok, true, removed.raw);
      assert.deepEqual(listed(), []);
    })
);

test(
  'sensitive extension flows refuse without acknowledge true and change nothing',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ flow, listed, extDir }) => {
      for (const [name, params] of [
        ['extension-install', { path: extDir }],
        ['extension-install', { path: extDir, acknowledge: false }],
        ['extension-uninstall', { id: 'a'.repeat(32) }],
        ['extension-reload', { id: 'a'.repeat(32), path: extDir }],
        ['extension-action', { id: 'a'.repeat(32) }],
      ]) {
        const result = flow(name, params);
        assert.equal(result.ok, false, JSON.stringify([name, params]));
      }
      assert.deepEqual(listed(), []);
    })
);

test(
  'pwa-state reaches the real PWA handler of the pipe host, and pwa-install refuses without acknowledge',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ flow, webPort }) => {
      const url = `http://127.0.0.1:${webPort}/`;
      const state = flow('pwa-state', { manifestId: url });
      assert.doesNotMatch(state.raw, /-32601/, state.raw);
      assert.ok(state.ok || /-32602/.test(state.raw), state.raw);
      const install = flow('pwa-install', { manifestId: url });
      assert.equal(install.ok, false);
    })
);
