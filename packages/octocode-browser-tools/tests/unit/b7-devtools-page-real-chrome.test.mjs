// B7-R1: a URL built at run time escapes the call-text check, so the document JS runs in is checked
// itself. A page of the approved browser that page JS sent to another browser's DevTools endpoint
// runs no further JS: the plan refuses its next JS step, and a script or snapshot refuses the tab at
// selection. A loopback dev server reached the same way stays usable, and a plan can still navigate
// the tab back.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { skip, withSite } from './tool-depth-fixture.mjs';

const MARK = 'OTHER-BROWSER-TAB';
const REFUSED = /DEVTOOLS_ENDPOINT_PAGE/;

/** A loopback HTTP server; `devtools` makes it answer /json/version and /json/list like a browser. */
async function loopbackServer({ devtools }) {
  const requests = [];
  let upgrades = 0;
  const server = createServer((req, res) => {
    requests.push(req.url);
    const { port } = server.address();
    if (devtools && req.url === '/json/version') {
      res.setHeader('content-type', 'application/json');
      return res.end(
        JSON.stringify({
          Browser: 'FakeChrome/1.0',
          webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/browser/other`,
        })
      );
    }
    if (devtools && req.url === '/json/list') {
      res.setHeader('content-type', 'application/json');
      return res.end(JSON.stringify([{ id: MARK, type: 'page' }]));
    }
    if (devtools) return res.writeHead(404).end();
    res.setHeader('content-type', 'text/html');
    return res.end('<!doctype html><title>dev</title><p>dev-app</p>');
  });
  server.on('upgrade', (_req, socket) => {
    upgrades++;
    socket.destroy();
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  return {
    port,
    requests,
    upgrades: () => upgrades,
    // The port as arithmetic, so no URL with it appears in the call's text.
    computed: `(${port - 1} + 1)`,
    close: () =>
      new Promise(resolve => {
        server.closeAllConnections();
        server.close(resolve);
      }),
  };
}

/** A plan whose first step sends the page to a URL built at run time, then reads the page. */
const sendThenRead = (server, path) => ({
  steps: [
    {
      op: 'evaluate',
      expression: `location.href = 'http://127.0.0.1:' + ${server.computed} + '${path}'; 1`,
    },
    { op: 'wait', ms: 500 },
    { op: 'evaluate', expression: 'document.body.innerText' },
  ],
});

test(
  'page JS cannot run in another browser’s DevTools endpoint it navigated to; a dev server stays usable',
  { skip, timeout: 180000 },
  async () => {
    const other = await loopbackServer({ devtools: true });
    const dev = await loopbackServer({ devtools: false });
    try {
      await withSite(async ({ cwd, base, connection, call, ok }) => {
        const devReply = await ok('run', {
          connection,
          plan: sendThenRead(dev, '/'),
        });
        assert.match(JSON.stringify(devReply), /dev-app/);

        const reached = await call('run', {
          connection,
          plan: sendThenRead(other, '/json/list'),
        });
        assert.ok(reached.refused, JSON.stringify(reached));
        assert.match(reached.refused, REFUSED);
        assert.match(reached.refused, new RegExp(`port ${other.port}`));
        assert.doesNotMatch(reached.refused, new RegExp(MARK));
        assert.ok(
          other.requests.includes('/json/list'),
          'the navigation itself reached the other endpoint'
        );
        assert.equal(other.upgrades(), 0, 'no socket to the other browser');

        // The tab now sits on the other endpoint: a script refuses it at selection.
        writeFileSync(
          join(cwd, 'read.mjs'),
          `export async function run(cdp) {
  return (await cdp.send('Runtime.evaluate', { expression: 'document.body.innerText', returnByValue: true })).result.value;
}\n`
        );
        const scripted = await call('script', {
          file: 'read.mjs',
          acknowledge: true,
          connection,
        });
        assert.match(scripted.refused ?? '', REFUSED, JSON.stringify(scripted));
        assert.doesNotMatch(scripted.refused, new RegExp(MARK));

        // A plan can navigate it back, then read again.
        const back = await ok('run', {
          connection,
          plan: {
            steps: [
              { op: 'goto', url: `${base}/` },
              { op: 'evaluate', expression: 'document.title' },
            ],
          },
        });
        assert.match(JSON.stringify(back), /depth-fixture/);
        assert.equal(other.upgrades(), 0);
      });
    } finally {
      await other.close();
      await dev.close();
    }
  }
);
