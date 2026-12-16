// B7: consent to act on a browser this package did not launch is asked once, through open with
// attach and acknowledge. Every route that reaches such a browser stays behind that consent: a
// page of an approved browser sent to another browser's DevTools endpoint, a script's own network,
// cookie import and export, cleanup of tracked contexts, and a browser swapped on the port after the
// check. The browser without consent sees no command at all.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { WebSocketServer } from 'ws';
import { freePortText as freePort } from '../fixtures/free-port.mjs';

const skill = join(import.meta.dirname, '../..');
const FAKE = join(skill, 'tests/fixtures/fake-chrome.mjs');
const OPEN = join(skill, 'dist/engine/open-browser.mjs');
const CLI = join(skill, 'dist/engine/cli.mjs');
const COOKIES = join(skill, 'dist/engine/cookie-bridge.mjs');
const { updateSessionMeta } = await import(
  join(skill, 'dist/engine/session-meta.mjs')
);
const REFUSAL = /did not launch is listening on port/;
const SECRET = 'USER-SESSION-TOKEN';

/**
 * A DevTools endpoint in this process that no workspace launched or approved. It logs every HTTP
 * request and every CDP command. `ids` names the browser launch each /json/version reports: the
 * first `swapAfter` answers name ids[0], later ones ids[1] (a restart or a takeover of the port).
 */
async function otherBrowser({ ids = ['other'], swapAfter = Infinity } = {}) {
  const log = [];
  let versions = 0;
  const server = createServer((req, res) => {
    const { port } = server.address();
    res.setHeader('content-type', 'application/json');
    log.push({ kind: 'http', url: req.url });
    if (req.url === '/json/version') {
      const id = versions++ < swapAfter ? ids[0] : ids[1];
      res.end(
        JSON.stringify({
          Browser: 'FakeChrome/1.0',
          webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/browser/${id}`,
        })
      );
    } else if (req.url === '/json' || req.url === '/json/list')
      res.end(
        JSON.stringify([
          {
            id: 'secret-tab',
            type: 'page',
            title: 'SECRET-PAGE',
            url: 'http://secret.test/inbox',
            webSocketDebuggerUrl: `ws://127.0.0.1:${port}/devtools/page/secret-tab`,
          },
        ])
      );
    else res.writeHead(404).end();
  });
  const sockets = new WebSocketServer({ server });
  sockets.on('connection', (socket, req) => {
    socket.on('message', data => {
      const { id, method } = JSON.parse(String(data));
      log.push({ kind: 'cdp', method, path: req.url });
      const result =
        method === 'SystemInfo.getProcessInfo'
          ? { processInfo: [{ type: 'browser', id: process.pid, cpuTime: 0 }] }
          : method === 'Storage.getCookies'
            ? {
                cookies: [
                  {
                    name: 'sid',
                    value: SECRET,
                    domain: 'example.com',
                    path: '/',
                    expires: -1,
                    size: 3 + SECRET.length,
                    httpOnly: true,
                    secure: true,
                    session: true,
                  },
                ],
              }
            : {};
      socket.send(JSON.stringify({ id, result }));
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    port: String(server.address().port),
    log,
    // CDP commands beyond the process lookup the consent check itself makes (SystemInfo).
    commands: () =>
      log
        .filter(row => row.kind === 'cdp')
        .map(row => row.method)
        .filter(method => method !== 'SystemInfo.getProcessInfo'),
    close: () =>
      new Promise(resolve => {
        for (const client of sockets.clients) client.terminate();
        sockets.close();
        server.closeAllConnections();
        server.close(resolve);
      }),
  };
}

/** A plain loopback web server (a dev server): it is not a browser. */
async function webServer() {
  const server = createServer((req, res) =>
    res.writeHead(req.url === '/json/version' ? 404 : 200).end('<p>app</p>')
  );
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    port: String(server.address().port),
    close: () =>
      new Promise(resolve => {
        server.closeAllConnections();
        server.close(resolve);
      }),
  };
}

/** The fake browser approved with open attach + acknowledge: the one the calls below act on. */
async function approvedBrowser(cwd) {
  const port = await freePort();
  const child = spawn(
    process.execPath,
    [FAKE, `--remote-debugging-port=${port}`],
    {
      stdio: ['ignore', 'pipe', 'inherit'],
    }
  );
  await new Promise((resolve, reject) => {
    child.stdout.once('data', resolve);
    child.once('exit', reject);
  });
  await fetch(`http://127.0.0.1:${port}/json/new?http://example.test/`, {
    method: 'PUT',
  });
  const opened = await node(cwd, OPEN, [
    '--port',
    port,
    '--attach',
    '--acknowledge',
  ]);
  assert.equal(opened.status, 0, opened.stdout + opened.stderr);
  return {
    port,
    pageLog: async () => (await fetch(`http://127.0.0.1:${port}/__log`)).json(),
    stop: () =>
      new Promise(resolve => {
        if (child.exitCode !== null) return resolve();
        child.once('exit', resolve);
        child.kill();
      }),
  };
}

const workspace = () => realpathSync(mkdtempSync(join(tmpdir(), 'octo-b7-')));

/** Runs a node script without blocking this process, which serves the fake browsers. */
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

test('a plan on an approved browser cannot open another browser’s DevTools endpoint; a dev server stays reachable', async () => {
  const cwd = workspace();
  const other = await otherBrowser();
  const app = await webServer();
  const own = await approvedBrowser(cwd);
  const run = url =>
    node(cwd, CLI, [
      'run',
      '--port',
      own.port,
      '--json',
      JSON.stringify({ steps: [{ op: 'goto', url }] }),
    ]);
  try {
    const devtoolsUrl = `http://127.0.0.1:${other.port}/json/list`;
    const refused = await run(devtoolsUrl);
    assert.notEqual(refused.status, 0, refused.stdout);
    assert.match(refused.stderr, REFUSAL);
    assert.match(refused.stderr, new RegExp(`port ${other.port}`));
    // The same endpoint written another way Chrome accepts is the same endpoint.
    const spelled = await run(`http://localhost:${other.port}/json/list`);
    assert.notEqual(spelled.status, 0, spelled.stdout);
    assert.match(spelled.stderr, REFUSAL);
    const navigated = (await own.pageLog()).filter(
      row => row.kind === 'cdp' && row.method === 'Page.navigate'
    );
    assert.deepEqual(
      navigated.filter(row => row.url?.includes(other.port)),
      [],
      'the approved browser never navigated to the other endpoint'
    );
    assert.deepEqual(other.commands(), [], 'the other browser got no command');

    const appUrl = `http://127.0.0.1:${app.port}/`;
    // The fake browser does not finish a goto, so the navigation it receives is the evidence.
    const allowed = await run(appUrl);
    assert.doesNotMatch(allowed.stderr, REFUSAL);
    assert.ok(
      (await own.pageLog()).some(
        row => row.method === 'Page.navigate' && row.url === appUrl
      ),
      'a loopback dev server is still a normal navigation'
    );
  } finally {
    await own.stop();
    await other.close();
    await app.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('open url on an approved browser cannot load another browser’s DevTools endpoint', async () => {
  const cwd = workspace();
  const other = await otherBrowser();
  const own = await approvedBrowser(cwd);
  try {
    const refused = await node(cwd, OPEN, [
      '--port',
      own.port,
      '--attach',
      '--acknowledge',
      '--url',
      `http://127.0.0.1:${other.port}/json/list`,
    ]);
    assert.notEqual(refused.status, 0, refused.stdout);
    assert.match(refused.stdout + refused.stderr, REFUSAL);
    assert.deepEqual(other.commands(), []);
  } finally {
    await own.stop();
    await other.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('a script on an approved browser reaches only that browser’s port over the network', async () => {
  const cwd = workspace();
  const other = await otherBrowser();
  const own = await approvedBrowser(cwd);
  try {
    // The port is computed at run time, so only the sandbox can stop the request.
    const [head, tail] = [other.port.slice(0, 2), other.port.slice(2)];
    const script = join(cwd, 'probe.mjs');
    writeFileSync(
      script,
      `export async function run() {
  const port = Number('${head}' + '${tail}');
  const reply = await fetch('http://127.0.0.1:' + port + '/json/version');
  return (await reply.json()).webSocketDebuggerUrl;
}\n`
    );
    const reply = await node(cwd, CLI, [
      'script',
      script,
      '--port',
      own.port,
      '--acknowledge',
      'probe the network scope of a script',
    ]);
    assert.notEqual(reply.status, 0, reply.stdout);
    assert.match(
      reply.stdout + reply.stderr,
      new RegExp(`only loopback port ${own.port} allowed`)
    );
    assert.deepEqual(other.log, [], 'the other browser saw no request');

    // The script cannot move the pin to the other port through the guard's own API either.
    const guard = pathToFileURL(
      join(skill, 'dist/engine/cdp-runner-guard.mjs')
    );
    writeFileSync(
      script,
      `export async function run() {
  const port = Number('${head}' + '${tail}');
  const guard = await import('${guard.href}');
  guard.restrictNetworkToLocalhost({ allowedPort: port });
  return (await fetch('http://127.0.0.1:' + port + '/json/version')).status;
}\n`
    );
    const repinned = await node(cwd, CLI, [
      'script',
      script,
      '--port',
      own.port,
      '--acknowledge',
      'probe the network scope of a script',
    ]);
    assert.notEqual(repinned.status, 0, repinned.stdout);
    assert.match(
      repinned.stdout + repinned.stderr,
      new RegExp(`only loopback port ${own.port} allowed`)
    );
    assert.deepEqual(other.log, [], 'the other browser saw no request');
  } finally {
    await own.stop();
    await other.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('cookie export and import need consent for the browser they read or write', async () => {
  const cwd = workspace();
  const other = await otherBrowser();
  try {
    mkdirSync(join(cwd, '.octocode'), { recursive: true });
    const jar = join(cwd, '.octocode', 'jar.json');
    const exported = await node(cwd, COOKIES, [
      '--i-understand-secrets',
      '--from-port',
      other.port,
      '--confirm-domains',
      'example.com',
      '--export-storage-state',
      jar,
    ]);
    assert.notEqual(exported.status, 0, exported.stdout);
    assert.match(exported.stderr, REFUSAL);
    assert.equal(existsSync(jar), false);

    const given = join(cwd, '.octocode', 'given.json');
    writeFileSync(
      given,
      JSON.stringify({
        cookies: [
          {
            name: 'sid',
            value: 'planted',
            domain: 'example.com',
            path: '/',
            expires: -1,
            httpOnly: true,
            secure: true,
            sameSite: 'Lax',
          },
        ],
        origins: [],
      })
    );
    const injected = await node(cwd, COOKIES, [
      '--i-understand-secrets',
      '--to-port',
      other.port,
      '--from-storage-state',
      given,
    ]);
    assert.notEqual(injected.status, 0, injected.stdout);
    assert.match(injected.stderr, REFUSAL);
    assert.deepEqual(
      other.commands().filter(m => m.startsWith('Storage.')),
      [],
      'no cookie was read from or written to the browser without consent'
    );
    assert.doesNotMatch(exported.stdout + injected.stdout, new RegExp(SECRET));
  } finally {
    await other.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('cleanup disposes tracked contexts only on a browser this workspace may act on', async () => {
  const cwd = workspace();
  const other = await otherBrowser();
  try {
    updateSessionMeta(other.port, { contexts: { g: 'USER-CONTEXT' } }, cwd);
    const reply = await node(cwd, OPEN, ['--cleanup', '--port', other.port]);
    assert.equal(reply.status, 0, reply.stderr);
    assert.deepEqual(
      other.commands(),
      [],
      'no context was disposed on the browser without consent'
    );
    const last = JSON.parse(reply.stdout.trim().split('\n').pop());
    assert.equal(last.disposedContexts, 0);
  } finally {
    await other.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('a browser swapped on an approved port after the consent check gets no command', async () => {
  const evaluatePlan = JSON.stringify({
    steps: [{ op: 'evaluate', expression: '1' }],
  });
  for (const { command, extra, swapAfter } of [
    // Swapped before the runner looks: the runner's own /json/version shows another launch.
    { command: 'targets', extra: [], swapAfter: 1 },
    // Swapped between the runner's look and its connection to a tab.
    { command: 'run', extra: ['--json', evaluatePlan], swapAfter: 2 },
  ]) {
    const cwd = workspace();
    const other = await otherBrowser({
      ids: ['approved', 'swapped'],
      swapAfter,
    });
    try {
      updateSessionMeta(
        other.port,
        { browserEndpoint: '/devtools/browser/approved' },
        cwd
      );
      const reply = await node(cwd, CLI, [
        command,
        '--port',
        other.port,
        ...extra,
      ]);
      assert.notEqual(reply.status, 0, `${command}: ${reply.stdout}`);
      assert.match(reply.stderr, /not the one the consent check approved/);
      assert.doesNotMatch(reply.stdout, /SECRET-PAGE|secret\.test/);
      assert.deepEqual(
        other.commands(),
        [],
        `${command}: the swapped browser got no command`
      );
    } finally {
      await other.close();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
});

test('typed run (warm runner) keeps the same consent: other DevTools endpoints and swapped launches are refused', async () => {
  const { connectStdio } = await import('../fixtures/mcp-client.mjs');
  const cwd = workspace();
  const other = await otherBrowser();
  const swapping = await otherBrowser({
    ids: ['approved', 'swapped'],
    swapAfter: 1,
  });
  const own = await approvedBrowser(cwd);
  updateSessionMeta(
    swapping.port,
    { browserEndpoint: '/devtools/browser/approved' },
    cwd
  );
  const client = await connectStdio({
    command: process.execPath,
    args: [join(skill, 'bin/octocode-browser-tools.mjs')],
    cwd,
  });
  const text = reply => (reply.content ?? []).map(p => p.text ?? '').join('');
  try {
    const reached = await client.callTool({
      name: 'run',
      arguments: {
        connection: { port: Number(own.port) },
        plan: {
          steps: [
            { op: 'goto', url: `http://127.0.0.1:${other.port}/json/list` },
          ],
        },
      },
    });
    assert.equal(reached.isError, true, text(reached));
    assert.match(text(reached), REFUSAL);
    assert.deepEqual(other.commands(), []);

    const swapped = await client.callTool({
      name: 'run',
      arguments: {
        connection: { port: Number(swapping.port) },
        plan: { steps: [{ op: 'evaluate', expression: '1' }] },
      },
    });
    assert.equal(swapped.isError, true, text(swapped));
    assert.match(text(swapped), /not the one the consent check approved/);
    assert.doesNotMatch(text(swapped), /SECRET-PAGE|secret\.test/);
    assert.deepEqual(swapping.commands(), []);
  } finally {
    await client.close();
    await own.stop();
    await other.close();
    await swapping.close();
    rmSync(cwd, { recursive: true, force: true });
  }
});
