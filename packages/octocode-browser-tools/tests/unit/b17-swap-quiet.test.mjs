// B17: when the port changes hands between the runner's probe and its late identity check, the
// runner prints nothing about the browser that took the port: no selected tab, no target list, no
// selection error naming its tabs. Only the refusal. The network pin also takes a port given as text.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtempSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { WebSocketServer } from 'ws';

const skill = join(import.meta.dirname, '../..');
const CLI = join(skill, 'dist/engine/cli.mjs');
const GUARD = pathToFileURL(join(skill, 'dist/engine/cdp-runner-guard.mjs'));
const { updateSessionMeta } = await import(
  join(skill, 'dist/engine/session-meta.mjs')
);
const SWAPPED = /not the one the consent check approved/;
const LEAK = /secret\.test|SECRET-PAGE|secret-tab/;

/**
 * A DevTools endpoint whose /json/version names launch `approved` for the first `swapAfter`
 * answers and `swapped` after (another browser took the port). It lists one private tab and logs
 * every CDP command it receives.
 */
async function swappingBrowser(swapAfter) {
  const commands = [];
  let versions = 0;
  const server = createServer((req, res) => {
    const { port } = server.address();
    res.setHeader('content-type', 'application/json');
    if (req.url === '/json/version')
      res.end(
        JSON.stringify({
          Browser: 'FakeChrome/1.0',
          webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/browser/${versions++ < swapAfter ? 'approved' : 'swapped'}`,
        })
      );
    else if (req.url === '/json' || req.url === '/json/list')
      res.end(
        JSON.stringify(
          ['secret-tab', 'secret-tab-2'].map(id => ({
            id,
            type: 'page',
            title: 'SECRET-PAGE',
            url: `http://secret.test/${id}`,
            webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/page/${id}`,
          }))
        )
      );
    else res.writeHead(404).end();
  });
  const sockets = new WebSocketServer({ server });
  sockets.on('connection', socket =>
    socket.on('message', data => {
      const { id, method } = JSON.parse(String(data));
      if (method !== 'SystemInfo.getProcessInfo') commands.push(method);
      socket.send(JSON.stringify({ id, result: {} }));
    })
  );
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    port: String(server.address().port),
    commands,
    close: () =>
      new Promise(resolve => {
        for (const client of sockets.clients) client.terminate();
        sockets.close();
        server.closeAllConnections();
        server.close(resolve);
      }),
  };
}

const node = (cwd, file, args) =>
  new Promise(resolve => {
    const child = spawn(process.execPath, [file, ...args], {
      cwd,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', chunk => (stdout += chunk));
    child.stderr.on('data', chunk => (stderr += chunk));
    child.on('close', status => resolve({ status, stdout, stderr }));
  });

const evaluatePlan = JSON.stringify({
  steps: [{ op: 'evaluate', expression: '1' }],
});

test('a browser swapped after the runner probe: the refusal is all the runner prints', async () => {
  // /json/version answers: 1 the consent check, 2 the runner probe, 3 the late check (swapped).
  for (const selection of [
    // A tab is selected: its URL would print as the chosen target.
    ['--target-url', 'secret.test/secret-tab-2'],
    // No tab matches: the error would list every tab of the swapped browser.
    ['--target-url', 'nothing-matches'],
    // Two tabs match: the ambiguity would list both.
    ['--target-url', 'secret.test'],
  ]) {
    const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-b17-')));
    const browser = await swappingBrowser(2);
    try {
      updateSessionMeta(
        browser.port,
        { browserEndpoint: '/devtools/browser/approved' },
        cwd
      );
      const reply = await node(cwd, CLI, [
        'run',
        '--port',
        browser.port,
        ...selection,
        '--json',
        evaluatePlan,
      ]);
      const said = reply.stdout + reply.stderr;
      assert.notEqual(reply.status, 0, said);
      assert.match(reply.stderr, SWAPPED, `${selection.join(' ')}: ${said}`);
      assert.doesNotMatch(said, LEAK, `${selection.join(' ')} leaked: ${said}`);
      assert.deepEqual(
        browser.commands,
        [],
        'the swapped browser got no command'
      );
    } finally {
      await browser.close();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
});

test('typed run (warm runner) prints nothing of a browser swapped after its probe', async () => {
  const { connectStdio } = await import('../fixtures/mcp-client.mjs');
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'octo-b17-')));
  // Answers: 1 the adapter's consent check, 2 the warm runner probe, 3 its late check.
  const browser = await swappingBrowser(2);
  updateSessionMeta(
    browser.port,
    { browserEndpoint: '/devtools/browser/approved' },
    cwd
  );
  const client = await connectStdio({
    command: process.execPath,
    args: [join(skill, 'bin/octocode-browser-tools.mjs')],
    cwd,
  });
  try {
    const reply = await client.callTool({
      name: 'run',
      arguments: {
        connection: {
          port: Number(browser.port),
          targetUrl: 'secret.test/secret-tab-2',
        },
        plan: { steps: [{ op: 'evaluate', expression: '1' }] },
      },
    });
    const said = JSON.stringify(reply);
    assert.equal(reply.isError, true, said);
    assert.match(said, SWAPPED);
    assert.doesNotMatch(said, LEAK);
    assert.deepEqual(browser.commands, []);
  } finally {
    await client.close();
    await browser.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('the network pin takes a port given as text, and refuses a value that names no port', async () => {
  const other = createServer((_req, res) => res.end('other'));
  await new Promise(resolve => other.listen(0, '127.0.0.1', resolve));
  const pinned = String(other.address().port + 1);
  const script = `
    import assert from 'node:assert/strict';
    const guard = await import(${JSON.stringify(GUARD.href)});
    assert.throws(() => guard.restrictNetworkToLocalhost({ allowedPort: 'not-a-port' }), /network pin needs a port/);
    assert.throws(() => guard.restrictNetworkToLocalhost({ allowedPort: '70000' }), /network pin needs a port/);
    guard.restrictNetworkToLocalhost({ allowedPort: ${JSON.stringify(pinned)} });
    await assert.rejects(async () => fetch('http://127.0.0.1:${other.address().port}/'), /only loopback port ${pinned} allowed/);
    // The pin holds: the same port as a number is no change, another one is refused.
    guard.restrictNetworkToLocalhost({ allowedPort: ${Number(pinned)} });
    assert.throws(() => guard.restrictNetworkToLocalhost({ allowedPort: '${other.address().port}' }), /network pin change/);
    // Nor can later code add a second port as a pipe host.
    assert.throws(() => guard.restrictNetworkToLocalhost({ allowedPort: ${JSON.stringify(pinned)}, pipeHostPort: ${other.address().port} }), /network pin change blocked/);
    console.log('PINNED');
  `;
  // The browser's own pipe host, named with the first pin, stays reachable beside its port.
  const withHost = `
    import assert from 'node:assert/strict';
    const guard = await import(${JSON.stringify(GUARD.href)});
    guard.restrictNetworkToLocalhost({ allowedPort: ${JSON.stringify(pinned)}, pipeHostPort: '${other.address().port}' });
    assert.equal(await (await fetch('http://127.0.0.1:${other.address().port}/')).text(), 'other');
    await assert.rejects(async () => fetch('http://127.0.0.1:${Number(pinned) + 1}/'), /only loopback port ${pinned} allowed/);
    console.log('PINNED');
  `;
  try {
    for (const source of [script, withHost]) {
      const reply = await node(process.cwd(), '--input-type=module', [
        '-e',
        source,
      ]);
      assert.equal(reply.status, 0, reply.stderr);
      assert.match(reply.stdout, /PINNED/);
    }
  } finally {
    other.closeAllConnections();
    await new Promise(resolve => other.close(resolve));
  }
});
