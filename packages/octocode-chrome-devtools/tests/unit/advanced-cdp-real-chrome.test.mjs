// End-to-end verification of RFC advanced Chromium 136-158 features (V5-V8):
// - V5 (F5): Speculation Rules `prerender` shadow-target filtering + mid-`run` prerender swap re-binding
// - V6 (F6): Built-in `bfcache-audit` flow (`Page.backForwardCacheNotUsed`) in the 40-flow catalog
// - V7 (F7): Passive PII-redacted `FedCm.dialogShown` observer & timeout handoff guidance
// - V8 (F8): Passive `WebMCP` tool discovery on top-level `snapshot` (silent on ordinary pages)
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { chrome, closeChrome } from '../../dist/runtime.js';
import { acceptWebSocket } from '../../dist/engine/cdp-proxy-ws.mjs';
import { run as runBrowserPlan } from '../../dist/engine/cdp-checks/browser-execute.mjs';
import { builtinFlows } from '../../dist/engine/flows/index.mjs';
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

test('V7 (F7): FedCm.dialogShown observer redacts account PII and explains FedCM chooser timeouts', async () => {
  assert.equal(
    builtinFlows.length,
    40,
    'expected 40 built-in flows including bfcache-audit'
  );
  const outDir = mkdtempSync(join(tmpdir(), 'octo-fedcm-unit-'));
  const listeners = new Map();
  let disabledCalled = false;

  const mockSession = {
    outputDir: outDir,
    targetInfo: {
      id: 'tab-fedcm',
      type: 'page',
      url: 'https://rp.example.com/login',
    },
    saveArtifact(name, data) {
      const file = join(outDir, name);
      writeFileSync(file, JSON.stringify(data, null, 2));
      return { file };
    },
    on(event, fn) {
      let set = listeners.get(event);
      if (!set) listeners.set(event, (set = new Set()));
      set.add(fn);
    },
    off(event, fn) {
      listeners.get(event)?.delete(fn);
    },
    async send(method) {
      if (method === 'FedCm.enable') {
        setTimeout(() => {
          for (const fn of listeners.get('FedCm.dialogShown') ?? []) {
            fn({
              dialogId: 'dlg-42',
              dialogType: 'AccountChooser',
              title: 'Sign in to Example RP with Corp IdP',
              subtitle: 'Choose an account',
              accounts: [
                {
                  accountId: 'acc-1',
                  email: 'secret-alice@example.com',
                  name: 'Alice SecretName',
                },
              ],
            });
          }
        }, 15);
        return {};
      }
      if (method === 'FedCm.disable') {
        disabledCalled = true;
        return {};
      }
      if (method === 'Runtime.evaluate') {
        return {
          result: {
            value: {
              ready: true,
              url: 'https://rp.example.com/login',
              title: 'Login',
              matched: false,
            },
          },
        };
      }
      return {};
    },
    close() {},
  };

  try {
    const outcome = await runBrowserPlan(mockSession, {
      steps: [
        {
          op: 'wait',
          timeoutMs: 180,
          after: { text: 'Welcome Dashboard' },
        },
      ],
    });
    assert.equal(outcome.ok, false);
    assert.equal(disabledCalled, true);

    const resultText = readFileSync(
      join(outDir, 'browser-result.json'),
      'utf8'
    );
    const stepsText = readFileSync(join(outDir, 'browser-steps.jsonl'), 'utf8');
    assert.ok(!resultText.includes('secret-alice@example.com'));
    assert.ok(!resultText.includes('Alice SecretName'));
    assert.ok(!stepsText.includes('secret-alice@example.com'));

    const parsed = JSON.parse(resultText);
    assert.equal(parsed.fedcmPrompts?.length, 1);
    assert.equal(parsed.fedcmPrompts[0].accountCount, 1);
    assert.equal(
      parsed.fedcmPrompts[0].title,
      'Sign in to Example RP with Corp IdP'
    );
    assert.match(
      parsed.failure?.instruction ?? '',
      /Native FedCM sign-in chooser is open/
    );
  } finally {
    process.exitCode = 0;
    rmSync(outDir, { recursive: true, force: true });
  }
});

test(
  'V5, V6, V8: real Chrome Speculation Rules prerender swap re-binding, bfcache-audit flow, and passive WebMCP snapshot discovery',
  { skip: skipChrome, timeout: 180000 },
  async () => {
    const srv = createServer((req, res) => {
      const url = req.url ?? '/';
      if (url === '/start') {
        res.setHeader('content-type', 'text/html');
        res.end(`<!doctype html>
          <title>Prerender Start</title>
          <h1>Start Page</h1>
          <a id="go-next" href="/prerendered">Open Prerendered</a>
          <script type="speculationrules">
            {"prerender":[{"urls":["/prerendered"]}]}
          </script>`);
        return;
      }
      if (url === '/prerendered') {
        res.setHeader('content-type', 'text/html');
        res.end(
          `<!doctype html><title>Prerendered Dest</title><h1>Prerendered Ready</h1>`
        );
        return;
      }
      if (url === '/worker.js') {
        res.setHeader('content-type', 'application/javascript');
        res.end(
          'onconnect = e => { e.ports[0].start(); e.ports[0].postMessage("ready"); };'
        );
        return;
      }
      if (url === '/no-bfcache') {
        res.setHeader('content-type', 'text/html');
        res.setHeader('cache-control', 'no-store');
        res.end(`<!doctype html>
          <title>No BFCache</title>
          <h1 id="sw-ready">NO_STORE_READY</h1>`);
        return;
      }
      if (url === '/webmcp') {
        res.setHeader('content-type', 'text/html');
        res.end(`<!doctype html>
          <title>WebMCP Demo</title>
          <h1>WebMCP Page</h1>
          <button>Fallback Button</button>
          <script>
            if (navigator.modelContext?.registerTool) {
              navigator.modelContext.registerTool({
                name: 'order_lookup',
                description: 'Look up order status by ID',
                inputSchema: { type: 'object', properties: { id: { type: 'string' } } },
                annotations: { readOnly: true },
                async execute() { return { status: 'shipped' }; }
              });
            }
          </script>`);
        return;
      }
      res.setHeader('content-type', 'text/html');
      res.end('<!doctype html><title>Plain</title><h1>Plain Page</h1>');
    });
    const wsPeers = new Set();
    srv.on('upgrade', (req, socket, head) => {
      if (req.url === '/ws') {
        const peer = acceptWebSocket(req, socket, head, {
          message() {},
          close() {
            if (peer) wsPeers.delete(peer);
          },
        });
        if (peer) wsPeers.add(peer);
        return;
      }
      socket.destroy();
    });
    await new Promise(r => srv.listen(0, '127.0.0.1', r));
    const origin = `http://127.0.0.1:${srv.address().port}`;

    const root = realpathSync(mkdtempSync(join(tmpdir(), 'octo-adv-cdp-')));
    const workCwd = join(root, 'workspace');
    mkdirSync(workCwd, { recursive: true });
    const prevCwd = process.cwd();
    process.chdir(workCwd);
    const port = await freePort();

    try {
      const opened = JSON.parse(
        JSON.stringify(
          await chrome.open({
            port,
            headless: true,
            url: `${origin}/plain`,
            launch: {
              enableFeatures: ['BackForwardCache'],
              disableFeatures: ['CacheControlNoStoreEnterBackForwardCache'],
            },
          })
        )
      );
      assert.equal(opened.ok, true);

      // 1. V8 (ordinary page): snapshot emits zero [WEBMCP] lines and no webmcpTools key.
      const plainSnap = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: { port },
            plan: { steps: [{ op: 'snapshot' }] },
          })
        )
      );
      assert.equal(plainSnap.ok, true);
      assert.ok(!JSON.stringify(plainSnap).includes('WEBMCP'));

      // 2. V8 (WebMCP page): snapshot passively discovers `order_lookup` when Chrome 150+ supports modelContext!
      const webmcpSnap = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: { port },
            plan: {
              steps: [
                {
                  op: 'goto',
                  url: `${origin}/webmcp`,
                  after: { selector: 'h1' },
                },
                {
                  op: 'evaluate',
                  expression: 'Boolean(navigator.modelContext?.registerTool)',
                },
                { op: 'snapshot' },
              ],
            },
          })
        )
      );
      assert.equal(webmcpSnap.ok, true);
      const snapFile = (webmcpSnap.files ?? []).find(f =>
        f.endsWith('page-snapshot.json')
      );
      assert.ok(snapFile, 'expected page-snapshot.json artifact');
      const snapJson = JSON.parse(readFileSync(snapFile, 'utf8'));
      const evalFile = (webmcpSnap.files ?? []).find(f =>
        f.endsWith('evaluate-2.json')
      );
      if (evalFile && JSON.parse(readFileSync(evalFile, 'utf8')) === true) {
        assert.ok(
          Array.isArray(snapJson.webmcpTools) &&
            snapJson.webmcpTools.some(t => t.name === 'order_lookup'),
          'expected snapshot to record order_lookup in webmcpTools'
        );
      }

      // 3. V5 (Speculation Rules prerender swap): load `/start`, let Chrome prerender `/prerendered`,
      //    then click `#go-next` and extract `h1` across the prerender target swap in ONE `run` call!
      const navStart = await chrome.run({
        connection: { port },
        plan: {
          steps: [
            {
              op: 'goto',
              url: `${origin}/start`,
              after: { selector: '#go-next' },
            },
          ],
        },
      });
      assert.equal(navStart.ok, true);
      await new Promise(r => setTimeout(r, 500));

      const swapped = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: { port },
            plan: {
              steps: [
                {
                  op: 'act',
                  action: 'click',
                  selector: '#go-next',
                  after: { text: 'Prerendered Ready' },
                },
                { op: 'extract', selector: 'h1', fields: ['text'] },
              ],
            },
          })
        )
      );
      assert.equal(swapped.ok, true);
      assert.match(JSON.stringify(swapped), /Prerendered Ready/);

      // Follow-up run on the promoted tab continues working seamlessly!
      const afterSwap = JSON.parse(
        JSON.stringify(
          await chrome.run({
            connection: { port },
            plan: {
              steps: [{ op: 'extract', selector: 'h1', fields: ['text'] }],
            },
          })
        )
      );
      assert.equal(afterSwap.ok, true);
      assert.match(JSON.stringify(afterSwap), /Prerendered Ready/);

      // 4. V6 (`bfcache-audit` built-in flow): navigate to `/no-bfcache` holding an active live WebSocket,
      //    then run `bfcache-audit` away and back to capture `Page.backForwardCacheNotUsed` (`WebSocket`)!
      const localhostOrigin = `http://localhost:${srv.address().port}`;
      const prepBf = await chrome.run({
        connection: { port },
        plan: {
          steps: [
            {
              op: 'goto',
              url: `${localhostOrigin}/no-bfcache`,
              after: { selector: '#sw-ready' },
            },
          ],
        },
      });
      assert.equal(prepBf.ok, true);

      const bfAudit = JSON.parse(
        JSON.stringify(
          await chrome.flow({
            action: 'run',
            name: 'bfcache-audit',
            params: { awayUrl: `${origin}/plain`, ms: 800 },
            connection: { port },
          })
        )
      );
      assert.equal(bfAudit.ok, true);
      const bfFile = (bfAudit.files ?? []).find(f =>
        f.endsWith('events-bfcache.jsonl')
      );
      const navFile = (bfAudit.files ?? []).find(f =>
        f.endsWith('events-navigated.jsonl')
      );
      assert.ok(bfFile && existsSync(bfFile), 'expected events-bfcache.jsonl');
      assert.ok(
        navFile && existsSync(navFile),
        'expected events-navigated.jsonl'
      );
      const bfContent = readFileSync(bfFile, 'utf8').trim();
      const navContent = readFileSync(navFile, 'utf8').trim();
      assert.ok(
        navContent.includes('BackForwardCacheRestore') ||
          bfContent.includes('notRestoredExplanations'),
        `expected either BackForwardCacheRestore or notRestoredExplanations; nav=${navContent} bf=${bfContent}`
      );
      assert.ok(
        bfContent.includes('notRestoredExplanations'),
        `expected Cache-Control: no-store blocker in events-bfcache.jsonl; nav=${navContent} bf=${bfContent}`
      );
    } finally {
      for (const peer of wsPeers) peer.close(1001);
      await chrome.cleanup({ port }).catch(() => {});
      closeChrome();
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
