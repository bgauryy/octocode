// An http(s) remote endpoint is resolved through /json/version; its credentials go only to the host the
// user named. A fake endpoint (no browser) names another host and records every request it receives.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { resolveRemoteWebSocket } from '../../dist/engine/remote-browser.mjs';

const SECRET = 'sekret-key-123';

const serve = handler =>
  new Promise(resolve => {
    const requests = [];
    const server = createServer((req, res) => {
      requests.push({ url: req.url, headers: req.headers });
      handler(req, res, server.address().port);
    }).listen(0, '127.0.0.1', () =>
      resolve({ server, requests, port: server.address().port })
    );
  });
const json = (res, body) => {
  res.writeHead(200, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
};

test('a /json/version naming another host is refused and the secret goes nowhere else', async () => {
  const elsewhere = await serve((_req, res) => json(res, {}));
  const fake = await serve((_req, res) =>
    json(res, {
      webSocketDebuggerUrl: `ws://localhost:${elsewhere.port}/devtools/browser/x`,
    })
  );
  try {
    await assert.rejects(
      resolveRemoteWebSocket(
        `http://user:${SECRET}@127.0.0.1:${fake.port}/?key=${SECRET}`
      ),
      error => {
        assert.ok(!error.message.includes(SECRET), error.message);
        assert.match(error.message, /ws:\/\/|wss:\/\//);
        return true;
      }
    );
    assert.equal(
      elsewhere.requests.length,
      0,
      'the other host was never contacted'
    );
  } finally {
    fake.server.close();
    elsewhere.server.close();
  }
});

test('a /json/version naming the same host reuses the query and sends the credentials only there', async () => {
  const fake = await serve((_req, res, port) =>
    json(res, {
      webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/browser/x`,
    })
  );
  try {
    const resolved = await resolveRemoteWebSocket(
      `http://user:${SECRET}@127.0.0.1:${fake.port}/?key=${SECRET}`
    );
    const ws = new URL(resolved.url);
    assert.equal(ws.host, `127.0.0.1:${fake.port}`);
    assert.equal(ws.searchParams.get('key'), SECRET);
    assert.equal(ws.username, '');
    assert.match(resolved.headers.authorization, /^Basic /);
    assert.equal(fake.requests.length, 1);
    assert.ok(fake.requests[0].url.startsWith('/json/version'));
  } finally {
    fake.server.close();
  }
});

test('a redirect from the endpoint is not followed', async () => {
  const elsewhere = await serve((_req, res) => json(res, {}));
  const fake = await serve((_req, res) => {
    res.writeHead(302, { location: `http://127.0.0.1:${elsewhere.port}/x` });
    res.end();
  });
  try {
    await assert.rejects(
      resolveRemoteWebSocket(`http://127.0.0.1:${fake.port}/?key=${SECRET}`),
      error => !error.message.includes(SECRET)
    );
    assert.equal(elsewhere.requests.length, 0);
  } finally {
    fake.server.close();
    elsewhere.server.close();
  }
});
