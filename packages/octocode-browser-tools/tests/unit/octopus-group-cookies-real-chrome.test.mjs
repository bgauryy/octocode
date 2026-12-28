// End-to-end real-Chrome verification of:
// 1. Plain `open` uses a simple fresh isolated browser/tab (and refuses `open.group` without user credentials).
// 2. Credentialed `open` (`cookies` with `acknowledge: true`) defaults to grouping tabs in purple `'Octocode🐙'`
//    in Chrome's tab strip, filters strictly to approved `domains`, and injects cookies BEFORE initial `url` navigation.
// 3. Driving, extending (`group add`), listing (`group list`), and closing `'Octocode🐙'`.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { chrome, closeChrome } from '../../dist/runtime.js';
import { connectCDP } from '../../dist/engine/cdp-connection.mjs';
import { freePort } from '../fixtures/free-port.mjs';

const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...(process.env.PATH ?? '')
    .split(delimiter)
    .flatMap(dir =>
      ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
    ),
];
const skipChrome = !chromeCandidates.some(existsSync) && 'no Chrome installed';

test(
  'plain open stays group-free by default while credentialed or explicit group open creates purple Octocode🐙 visual tab group, enforces consent, and imports cookies before first load',
  { skip: skipChrome, timeout: 180000 },
  async () => {
    // 1. Consent gate: `open` with `cookies` without `acknowledge: true` is refused before touching Chrome.
    await assert.rejects(
      () =>
        chrome.open({
          port: 9222,
          cookies: { domains: ['example.com'] },
        }),
      /acknowledge: true/
    );

    const seenCookieHeaders = [];
    const srv = createServer((req, res) => {
      seenCookieHeaders.push({
        url: req.url,
        cookie: req.headers.cookie ?? '',
      });
      res.setHeader('content-type', 'text/html');
      res.end(
        `<!doctype html><title>Octo ${encodeURI(req.url)}</title><h1>Auth:${req.headers.cookie?.includes('octo_sid=vip-42') ? 'YES' : 'NO'}</h1>`
      );
    });
    await new Promise(r => srv.listen(0, '127.0.0.1', r));
    const appOrigin = `http://localhost:${srv.address().port}`;

    const root = realpathSync(
      mkdtempSync(join(tmpdir(), 'octo-group-cookies-'))
    );
    const fakeDefaultChromeDir = join(root, 'fake-default-chrome');
    const workCwd = join(root, 'workspace');
    mkdirSync(fakeDefaultChromeDir, { recursive: true });
    mkdirSync(workCwd, { recursive: true });

    const sourcePort = await freePort();
    const targetPort = await freePort();
    const prevCwd = process.cwd();
    const prevCookieDir = process.env.OCTO_DEFAULT_COOKIE_DIR;
    process.chdir(workCwd);
    process.env.OCTO_DEFAULT_COOKIE_DIR = fakeDefaultChromeDir;

    try {
      // Plain `open` launches a simple fresh headless isolated browser by default, with no group.
      const sourceOpened = JSON.parse(
        JSON.stringify(
          await chrome.open({
            port: sourcePort,
            url: 'about:blank',
          })
        )
      );
      assert.equal(sourceOpened.ok, true);
      assert.equal(sourceOpened.data.group, undefined);
      assert.match(sourceOpened.data.profileNote ?? '', /Headless/i);

      const sourceWs = new URL(sourceOpened.data.wsUrl);
      writeFileSync(
        join(fakeDefaultChromeDir, 'DevToolsActivePort'),
        `${sourcePort}\n${sourceWs.pathname}\n`,
        { mode: 0o600 }
      );

      // Seed both an approved `localhost` cookie and an unapproved `other.example` cookie in the source browser.
      const cdp = await connectCDP(sourceOpened.data.wsUrl);
      try {
        await cdp.send('Storage.setCookies', {
          cookies: [
            {
              name: 'octo_sid',
              value: 'vip-42',
              domain: 'localhost',
              path: '/',
            },
            {
              name: 'secret_other',
              value: 'never-copy',
              domain: 'other.example',
              path: '/',
            },
          ],
        });
      } finally {
        cdp.close();
      }

      // 2. Credentialed visible `open` (`headless: false` + `cookies` + `acknowledge: true`) creates purple `'Octocode🐙'`!
      const opened = JSON.parse(
        JSON.stringify(
          await chrome.open({
            port: targetPort,
            headless: false,
            // Synthetic cookies only. Keep the visible fixture off the login keychain.
            ...(process.platform === 'darwin'
              ? { launch: { chromeFlags: ['--use-mock-keychain'] } }
              : {}),
            url: `${appOrigin}/dashboard`,
            cookies: { domains: ['localhost'], from: 'default' },
            acknowledge: true,
          })
        )
      );
      assert.equal(opened.ok, true);
      assert.equal(opened.data.status, 'BROWSER_READY');
      assert.equal(opened.data.group, 'Octocode🐙');
      assert.equal(opened.data.visualTabGroup?.title, 'Octocode🐙');
      assert.equal(opened.data.visualTabGroup?.color, 'purple');
      assert.equal(opened.data.visualTabGroup?.grouped, 1);
      assert.equal(opened.data.cookies?.imported, true);
      assert.ok(!JSON.stringify(opened).includes('vip-42'));
      assert.ok(!JSON.stringify(opened).includes('never-copy'));

      // Verify the initial navigation to `/dashboard` ALREADY carried `octo_sid=vip-42` on the first request!
      const firstHit = seenCookieHeaders.find(h => h.url === '/dashboard');
      assert.ok(firstHit, 'expected /dashboard request');
      assert.match(firstHit.cookie, /octo_sid=vip-42/);

      // Verify unapproved `other.example` cookie was NOT copied into targetPort.
      const targetCdp = await connectCDP(opened.data.wsUrl);
      try {
        const { cookies: storedCookies } = await targetCdp.send(
          'Storage.getCookies',
          {}
        );
        assert.ok(storedCookies.some(c => c.name === 'octo_sid'));
        assert.ok(!storedCookies.some(c => c.name === 'secret_other'));
      } finally {
        targetCdp.close();
      }

      // 3. Extend `'Octocode🐙'` with a second tab (`tabs add`) and verify visual tab group updates to 2 tabs!
      const added = JSON.parse(
        JSON.stringify(
          await chrome.tabs({
            action: 'add',
            name: 'Octocode🐙',
            urls: [`${appOrigin}/settings`],
            port: targetPort,
          })
        )
      );
      assert.equal(added.ok, true);
      assert.equal(added.data.group, 'Octocode🐙');
      assert.equal(added.data.visualTabGroup?.title, 'Octocode🐙');
      assert.equal(added.data.visualTabGroup?.grouped, 2);

      // 4. Drive tab #2 via `connection: { port, group: 'Octocode🐙', groupIndex: 1 }` and verify
      //    both the Octocode favicon + purple-gradient automated tab UX AND clean `snapshot` AX output!
      const extracted = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: {
              port: targetPort,
              group: 'Octocode🐙',
              groupIndex: 1,
            },
            plan: {
              steps: [
                { op: 'snapshot' },
                { op: 'extract', selector: 'h1', fields: ['text'] },
                {
                  op: 'evaluate',
                  expression:
                    '({ hasOverlay: Boolean(document.getElementById("__octocode_automated_ux__")), hasOctoFavicon: Boolean(document.querySelector("link[data-octocode-ui=\\"1\\"]")?.getAttribute("href")?.startsWith("data:image/png;base64,")) })',
                },
              ],
            },
          })
        )
      );
      assert.equal(extracted.ok, true);
      assert.match(JSON.stringify(extracted), /Auth:YES/);
      assert.match(JSON.stringify(extracted), /"hasOverlay":true/);
      assert.match(JSON.stringify(extracted), /"hasOctoFavicon":true/);
      // `aria-hidden="true"` + `inert` keeps our visual automation badge out of agent `snapshot` refs!
      assert.ok(!JSON.stringify(extracted).includes('Octocode🐙 · Automated'));

      // 5. Verify `tabs groups` reports `'Octocode🐙'` cleanly, then close the group.
      const listed = JSON.parse(
        JSON.stringify(
          await chrome.tabs({ action: 'groups', port: targetPort })
        )
      );
      assert.equal(listed.ok, true);
      const octoGroup = listed.data.groups.find(g => g.name === 'Octocode🐙');
      assert.ok(octoGroup);
      assert.equal(octoGroup.tabCount, 2);

      const closed = await chrome.tabs({
        action: 'close',
        name: 'Octocode🐙',
        port: targetPort,
      });
      assert.equal(closed.ok, true);
      assert.equal(closed.data.closed, true);

      // 6. `defaultBrowser: true` is strictly non-headless, ALWAYS enforces `'Octocode🐙'`,
      //    hides & protects personal tabs outside `'Octocode🐙'`, blocks `Browser.close`, and `cleanup` preserves user Chrome!
      await assert.rejects(
        () => chrome.open({ defaultBrowser: true, port: 9225 }),
        /acknowledge: true/
      );
      await assert.rejects(
        () =>
          chrome.open({
            defaultBrowser: true,
            headless: true,
            acknowledge: true,
            port: 9225,
          }),
        /cannot combine with headless/
      );
      await assert.rejects(
        () =>
          chrome.open({
            defaultBrowser: true,
            group: 'false',
            acknowledge: true,
            port: 9225,
          }),
        /Octocode🐙/
      );
      await assert.rejects(
        () =>
          chrome.open({
            defaultBrowser: true,
            group: 'other-group',
            acknowledge: true,
            port: 9225,
          }),
        /Octocode🐙/
      );

      // Seed a simulated "personal" tab directly in `sourcePort` BEFORE opening `bridgePort`!
      const personalTabCdp = await connectCDP(sourceOpened.data.wsUrl);
      let personalTabId = '';
      try {
        const createdPersonal = await personalTabCdp.send(
          'Target.createTarget',
          { url: `${appOrigin}/personal-private-tab` }
        );
        personalTabId = createdPersonal.targetId;
      } finally {
        personalTabCdp.close();
      }
      assert.ok(personalTabId);

      const bridgePort = await freePort();
      const bridged = JSON.parse(
        JSON.stringify(
          await chrome.open({
            defaultBrowser: true,
            acknowledge: true,
            port: bridgePort,
            url: `${appOrigin}/bridged`,
          })
        )
      );
      assert.equal(bridged.ok, true);
      assert.equal(bridged.data.defaultBrowser, true);
      assert.equal(bridged.data.isolated, false);
      assert.equal(bridged.data.group, 'Octocode🐙');

      // Personal tabs outside `Octocode🐙` are NEVER exposed by `tabs` or `/json/list`!
      const bridgedTargets = JSON.parse(
        JSON.stringify(await chrome.tabs({ port: bridgePort }))
      );
      assert.equal(bridgedTargets.ok, true);
      assert.ok(
        !JSON.stringify(bridgedTargets).includes('personal-private-tab'),
        'personal tabs outside Octocode🐙 must never be exposed'
      );
      assert.ok(!JSON.stringify(bridgedTargets).includes(personalTabId));

      // Creating a non-Octocode🐙 group on a defaultBrowser port is refused!
      await assert.rejects(
        () =>
          chrome.tabs({
            action: 'open',
            name: 'other',
            urls: [`${appOrigin}/other`],
            port: bridgePort,
          }),
        /Octocode🐙/
      );

      // Add a second page to `Octocode🐙` through the defaultBrowser bridge and verify `tabs groups`!
      const bridgedAdd = JSON.parse(
        JSON.stringify(
          await chrome.tabs({
            action: 'add',
            name: 'Octocode🐙',
            urls: [`${appOrigin}/bridged-second`],
            port: bridgePort,
          })
        )
      );
      assert.equal(bridgedAdd.ok, true);
      assert.equal(bridgedAdd.data.group, 'Octocode🐙');

      const bridgedGroups = JSON.parse(
        JSON.stringify(
          await chrome.tabs({ action: 'groups', port: bridgePort })
        )
      );
      assert.equal(bridgedGroups.ok, true);
      assert.equal(
        bridgedGroups.data.groups.find(g => g.name === 'Octocode🐙')?.tabCount,
        2
      );

      // Drive a plan through the bridge WITHOUT passing `connection.group` — automatically locks onto `Octocode🐙`!
      const bridgedRun = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: {
              port: bridgePort,
            },
            plan: {
              steps: [{ op: 'extract', selector: 'h1', fields: ['text'] }],
            },
          })
        )
      );
      assert.equal(bridgedRun.ok, true);
      assert.match(JSON.stringify(bridgedRun), /Auth:YES/);

      // Bridge refuses BOTH `Browser.close` AND `Target.closeTarget` on personal tabs outside `Octocode🐙`!
      const bridgeCdp = await connectCDP(bridged.data.wsUrl);
      try {
        await assert.rejects(
          () => bridgeCdp.send('Browser.close'),
          /Refusing Browser\.close/
        );
        await assert.rejects(
          () =>
            bridgeCdp.send('Target.closeTarget', { targetId: personalTabId }),
          /Refusing to close a personal tab/
        );
      } finally {
        bridgeCdp.close();
      }

      // `cleanup` stops the local bridge while keeping `sourcePort` (the user's browser) alive!
      const bridgeCleaned = JSON.parse(
        JSON.stringify(await chrome.cleanup({ port: bridgePort }))
      );
      assert.equal(bridgeCleaned.ok, true);
      assert.equal(bridgeCleaned.data.defaultBrowserBridgeStopped, true);
      assert.equal(bridgeCleaned.data.userBrowserPreserved, true);
      const stillAlive = await fetch(
        `http://127.0.0.1:${sourcePort}/json/version`
      ).then(r => r.json());
      assert.ok(stillAlive.webSocketDebuggerUrl);
    } finally {
      await chrome.cleanup({ port: targetPort }).catch(() => {});
      await chrome.cleanup({ port: sourcePort }).catch(() => {});
      closeChrome();
      if (prevCookieDir === undefined)
        delete process.env.OCTO_DEFAULT_COOKIE_DIR;
      else process.env.OCTO_DEFAULT_COOKIE_DIR = prevCookieDir;
      process.chdir(prevCwd);
      srv.close();
      rmSync(root, {
        recursive: true,
        force: true,
        maxRetries: 5,
        retryDelay: 50,
      });
    }
  }
);
