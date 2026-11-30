import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer, request as httpRequest } from 'node:http';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { acceptWebSocket } from '../../dist/engine/cdp-proxy-ws.mjs';
import { connectCDP } from '../../dist/engine/cdp-connection.mjs';
import {
  bridgeHttpAllowed,
  ensureDefaultBrowserBridge,
  extensionOriginAllowed,
  isPassiveJxaSetupMethod,
  stopDefaultBrowserBridge,
  unsupportedJxaMethodError,
} from '../../dist/engine/default-browser-bridge.mjs';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

async function startMockUpstream() {
  const pages = new Map([
    [
      'personal-1',
      {
        targetId: 'personal-1',
        type: 'page',
        title: 'Personal Mail',
        url: 'https://mail.example/',
      },
    ],
  ]);
  let seq = 1;
  const server = createServer((_req, res) => {
    res.writeHead(404).end();
  });
  server.on('upgrade', (req, socket, head) => {
    const peer = acceptWebSocket(req, socket, head, {
      message(text) {
        const msg = JSON.parse(text);
        const reply = (result = {}) =>
          peer.send(
            JSON.stringify({
              id: msg.id,
              result,
              ...(msg.sessionId ? { sessionId: msg.sessionId } : {}),
            })
          );
        if (msg.method === 'Browser.getVersion') {
          reply({
            product: 'Chrome/158.0.0.0',
            protocolVersion: '1.3',
            userAgent: 'Mozilla/5.0 Chrome/158.0.0.0',
            jsVersion: '15.8',
          });
        } else if (msg.method === 'Target.getTargets') {
          reply({ targetInfos: [...pages.values()] });
        } else if (msg.method === 'Target.createTarget') {
          const targetId = `octo-${seq++}`;
          pages.set(targetId, {
            targetId,
            type: 'page',
            title: 'Agent Tab',
            url: msg.params?.url ?? 'about:blank',
          });
          reply({ targetId });
        } else if (msg.method === 'Target.attachToTarget') {
          reply({ sessionId: `sess-${msg.params?.targetId}` });
        } else if (msg.method === 'Target.closeTarget') {
          pages.delete(msg.params?.targetId);
          reply({ success: true });
        } else {
          reply({});
        }
      },
      close() {},
    });
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen({ port: 0, host: '127.0.0.1' }, resolve);
  });
  const { port } = server.address();
  return {
    wsUrl: `ws://127.0.0.1:${port}/devtools/browser/mock`,
    pages,
    close: () =>
      new Promise(resolve => {
        server.closeAllConnections();
        server.close(() => resolve());
      }),
  };
}

function connectWsWithHeaders(port, pathname, headers) {
  return new Promise(resolve => {
    const req = httpRequest({
      host: '127.0.0.1',
      port: Number(port),
      path: pathname,
      headers: {
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key':
          Buffer.from('octocode-test-key').toString('base64'),
        ...headers,
      },
    });
    req.once('upgrade', (_res, socket) => {
      socket.destroy();
      resolve(true);
    });
    req.once('response', res => {
      res.resume();
      resolve(false);
    });
    req.once('error', () => resolve(false));
    req.once('close', () => resolve(false));
    req.end();
  });
}

test('default-browser bridge blocks web-origin /octocode-extension spoofing and cross-site HTTP CSRF while keeping personal tabs hidden', async () => {
  const upstream = await startMockUpstream();
  const stateDir = mkdtempSync(join(tmpdir(), 'octo-bridge-test-'));
  const listenPort = await freePort();
  try {
    const bridge = await ensureDefaultBrowserBridge({
      listenPort,
      upstreamWsUrl: upstream.wsUrl,
      family: 'chrome',
      stateDir,
    });
    assert.equal(bridge.reused, false);

    // 1. Untrusted web pages (even localhost dev servers) must NEVER hijack /octocode-extension.
    for (const origin of [
      'https://evil.example',
      'http://localhost:3000',
      'http://127.0.0.1:5173',
      'null',
    ]) {
      assert.equal(
        await connectWsWithHeaders(listenPort, '/octocode-extension', {
          Origin: origin,
        }),
        false,
        `expected /octocode-extension to reject Origin: ${origin}`
      );
    }

    // 2. Real Chrome MV3 extension Origin IS accepted on /octocode-extension.
    assert.equal(
      await connectWsWithHeaders(listenPort, '/octocode-extension', {
        Origin: 'chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
      }),
      true
    );

    // 3. Cross-site browser HTTP requests (CSRF against /json/new or /json/list) are rejected with 403.
    const csrfNew = await fetch(
      `http://127.0.0.1:${listenPort}/json/new?https://phish.example`,
      { headers: { Origin: 'https://evil.example' } }
    );
    assert.equal(csrfNew.status, 403);
    assert.equal(upstream.pages.size, 1, 'CSRF must not open a new tab');

    const secFetchCsrf = await fetch(
      `http://127.0.0.1:${listenPort}/json/new?https://phish.example`,
      { headers: { 'Sec-Fetch-Site': 'cross-site' } }
    );
    assert.equal(secFetchCsrf.status, 403);
    assert.equal(upstream.pages.size, 1);

    // 4. Legitimate loopback CLI calls hide personal tabs, create Octocode tabs, and block Browser.close.
    const initialList = await fetch(
      `http://127.0.0.1:${listenPort}/json/list`
    ).then(r => r.json());
    assert.deepEqual(initialList, []);

    const opened = await fetch(
      `http://127.0.0.1:${listenPort}/json/new?https://example.com`,
      { method: 'PUT' }
    ).then(r => r.json());
    assert.equal(opened.id, 'octo-1');

    const afterOpen = await fetch(
      `http://127.0.0.1:${listenPort}/json/list`
    ).then(r => r.json());
    assert.deepEqual(
      afterOpen.map(t => t.id),
      ['octo-1']
    );

    const closePersonal = await fetch(
      `http://127.0.0.1:${listenPort}/json/close/personal-1`
    );
    assert.equal(closePersonal.status, 403);

    const cdp = await connectCDP(bridge.wsUrl);
    try {
      await assert.rejects(
        () => cdp.send('Browser.close'),
        /Refusing Browser\.close/
      );
      await assert.rejects(
        () => cdp.send('Target.closeTarget', { targetId: 'personal-1' }),
        /Refusing to close a personal tab/
      );
    } finally {
      cdp.close();
    }
  } finally {
    await stopDefaultBrowserBridge(listenPort, stateDir);
    await upstream.close();
    rmSync(stateDir, { recursive: true, force: true });
  }
});

test('default-browser origin, CSRF, and JXA capability helpers enforce strict contracts', () => {
  assert.equal(extensionOriginAllowed(undefined), true);
  assert.equal(
    extensionOriginAllowed(
      'chrome-extension://abcdefghijklmnopabcdefghijklmnop'
    ),
    true
  );
  for (const bad of [
    'https://evil.example',
    'http://localhost:3000',
    'chrome-extension://UPPERCASE',
    'chrome-extension://short',
  ]) {
    assert.equal(extensionOriginAllowed(bad), false, bad);
  }

  assert.equal(bridgeHttpAllowed({ host: '127.0.0.1:9222' }), true);
  assert.equal(
    bridgeHttpAllowed({ host: 'evil.example:9222', origin: undefined }),
    false
  );
  assert.equal(
    bridgeHttpAllowed({
      host: '127.0.0.1:9222',
      origin: 'https://evil.example',
    }),
    false
  );
  assert.equal(
    bridgeHttpAllowed({
      host: '127.0.0.1:9222',
      'sec-fetch-site': 'cross-site',
    }),
    false
  );

  assert.equal(isPassiveJxaSetupMethod('Page.enable'), true);
  assert.equal(isPassiveJxaSetupMethod('Emulation.setEmulatedMedia'), true);
  assert.equal(isPassiveJxaSetupMethod('Accessibility.getFullAXTree'), false);
  assert.match(
    unsupportedJxaMethodError('Accessibility.getFullAXTree'),
    /chrome:\/\/inspect\/#remote-debugging/
  );
});
