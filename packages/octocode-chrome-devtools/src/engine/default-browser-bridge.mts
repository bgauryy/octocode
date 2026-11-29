#!/usr/bin/env node
// Loopback HTTP + WebSocket CDP bridge for Chrome 144+ `DevToolsActivePort` (`chrome://inspect/#remote-debugging`).
// Chrome's native default-profile remote debugging exposes ONLY a browser WebSocket (`/devtools/browser/<uuid>`),
// with no `/json/version` or `/json/list` HTTP endpoints, and prompts the user on each new upstream WebSocket.
// Holding one persistent upstream WebSocket here prompts the user ONCE, synthesizes `/json/*` and `/devtools/page/<id>`,
// detaches per-call page sessions cleanly, and blocks `Browser.close` so personal Chrome is never quit by accident.
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import {
  createServer,
  type IncomingMessage,
  type ServerResponse,
} from 'node:http';
import { platform } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { acceptWebSocket, type Peer } from './cdp-proxy-ws.mjs';
import { hostAllowed, originAllowed } from './cdp-proxy-server.mjs';
import {
  dataDirInUse,
  realProfileDataDir,
  type BrowserFamily,
} from './real-profile.mjs';
import { flagArgs } from './cli-flags.mjs';
import { cdpHttp, packageTmpDir, octocodeOutputBase } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';

export type DefaultBrowserDiscovery =
  | {
      kind: 'active-port';
      family: string;
      userDataDir: string;
      upstreamPort: string;
      upstreamWsUrl: string;
    }
  | {
      kind: 'running-locked';
      family: string;
      userDataDir: string;
    }
  | {
      kind: 'unlocked-profile';
      family: BrowserFamily;
      userDataDir: string;
    }
  | {
      kind: 'not-found';
    };

export type BridgeRecord = {
  pid: number;
  listenPort: string;
  upstreamWsUrl: string;
  family: string;
  startedAt: number;
};

const FAMILIES: readonly BrowserFamily[] = [
  'chrome',
  'chrome-canary',
  'brave',
  'chromium',
  'chrome-for-testing',
];

export const bridgeStateFile = (stateDir: string, port: string) =>
  join(stateDir, `cdp-default-bridge-${port}.json`);

function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** Discovers the user's default browser state (`DevToolsActivePort`, running lock, or unlocked profile). */
export function discoverDefaultBrowser(
  env: NodeJS.ProcessEnv = process.env,
  os: NodeJS.Platform = platform()
): DefaultBrowserDiscovery {
  const overrideDir = env.OCTO_DEFAULT_COOKIE_DIR?.trim();
  const candidates: { family: BrowserFamily; dir: string }[] = [
    ...(overrideDir ? [{ family: 'chrome' as const, dir: overrideDir }] : []),
    ...FAMILIES.map(family => ({
      family,
      dir: realProfileDataDir(family, os, env) ?? '',
    })).filter(entry => Boolean(entry.dir)),
  ];

  // 1. Prefer any candidate currently exposing `DevToolsActivePort`.
  for (const { family, dir } of candidates) {
    const file = join(dir, 'DevToolsActivePort');
    if (!existsSync(file)) continue;
    try {
      const [rawPort = '', rawPath = ''] = readFileSync(file, 'utf8')
        .split(/\r?\n/)
        .map(line => line.trim());
      if (
        !/^\d+$/.test(rawPort) ||
        Number(rawPort) < 1 ||
        Number(rawPort) > 65535
      )
        continue;
      const wsPath = rawPath.startsWith('/') ? rawPath : '/devtools/browser';
      return {
        kind: 'active-port',
        family,
        userDataDir: dir,
        upstreamPort: rawPort,
        upstreamWsUrl: `ws://127.0.0.1:${rawPort}${wsPath}`,
      };
    } catch {
      // Unreadable or transient file; continue scanning.
    }
  }

  // 2. Check if the primary default browser is running with remote debugging turned off.
  for (const { family, dir } of candidates) {
    if (!existsSync(dir)) continue;
    if (dataDirInUse(dir, os)) {
      return { kind: 'running-locked', family, userDataDir: dir };
    }
  }

  // 3. Otherwise look for an existing unlocked Default profile directory.
  for (const { family, dir } of candidates) {
    if (existsSync(join(dir, 'Default', 'Preferences'))) {
      return { kind: 'unlocked-profile', family, userDataDir: dir };
    }
  }

  return { kind: 'not-found' };
}

/** Stops any local `DevToolsActivePort` bridge running on `port` without touching the user's Chrome. */
export async function stopDefaultBrowserBridge(
  port: string,
  stateDir: string
): Promise<boolean> {
  const file = bridgeStateFile(stateDir, port);
  if (!existsSync(file)) return false;
  let record: BridgeRecord | null = null;
  try {
    record = JSON.parse(readFileSync(file, 'utf8')) as BridgeRecord;
  } catch {
    rmSync(file, { force: true });
    return false;
  }
  rmSync(file, { force: true });
  if (!record?.pid || !pidAlive(record.pid)) return false;
  try {
    process.kill(record.pid, 'SIGTERM');
  } catch {
    return false;
  }
  const deadline = Date.now() + 2500;
  while (Date.now() < deadline && pidAlive(record.pid)) {
    await new Promise(r => setTimeout(r, 60));
  }
  if (pidAlive(record.pid)) {
    try {
      process.kill(record.pid, 'SIGKILL');
    } catch {
      // Already exited.
    }
  }
  return true;
}

/** Starts (or reuses) the local loopback HTTP+WS CDP bridge for an upstream `ws://127.0.0.1:...` browser URL. */
export async function ensureDefaultBrowserBridge({
  listenPort,
  upstreamWsUrl,
  family,
  stateDir,
}: {
  listenPort: string;
  upstreamWsUrl: string;
  family: string;
  stateDir: string;
}): Promise<{ wsUrl: string; browser: string; reused: boolean; pid: number }> {
  const file = bridgeStateFile(stateDir, listenPort);
  if (existsSync(file)) {
    try {
      const existing = JSON.parse(readFileSync(file, 'utf8')) as BridgeRecord;
      if (
        existing.pid &&
        pidAlive(existing.pid) &&
        existing.upstreamWsUrl === upstreamWsUrl
      ) {
        const v = await cdpHttp(listenPort, '/json/version');
        if (v?.webSocketDebuggerUrl) {
          return {
            wsUrl: String(v.webSocketDebuggerUrl),
            browser: String(v.Browser ?? 'Chrome'),
            reused: true,
            pid: existing.pid,
          };
        }
      }
    } catch {
      // Stale bridge; replace below.
    }
    await stopDefaultBrowserBridge(listenPort, stateDir);
  }

  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  const selfPath = fileURLToPath(import.meta.url);
  const child = spawn(
    process.execPath,
    [
      selfPath,
      '--daemon',
      '--listen-port',
      listenPort,
      '--upstream-ws',
      upstreamWsUrl,
    ],
    {
      detached: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    }
  );

  const startup = await new Promise<{
    ok: boolean;
    browser?: string;
    error?: string;
  }>(resolveStart => {
    let out = '';
    let err = '';
    const timer = setTimeout(() => {
      resolveStart({
        ok: false,
        error:
          'Timed out waiting for Chrome remote-debugging approval (click Allow in Chrome if prompted)',
      });
    }, 25000);
    child.stdout.on('data', chunk => {
      out += String(chunk);
      const line = out.split('\n').find(l => l.trim().startsWith('{'));
      if (line) {
        clearTimeout(timer);
        try {
          resolveStart(JSON.parse(line));
        } catch {
          resolveStart({ ok: false, error: line });
        }
      }
    });
    child.stderr.on('data', chunk => {
      err += String(chunk);
    });
    child.once('exit', code => {
      clearTimeout(timer);
      resolveStart({
        ok: false,
        error: err.trim() || `Bridge exited with code ${code ?? 'unknown'}`,
      });
    });
  });

  child.stdout.destroy();
  child.stderr.destroy();
  child.unref();

  if (!startup.ok || !child.pid) {
    if (child.pid && pidAlive(child.pid)) {
      try {
        process.kill(child.pid, 'SIGKILL');
      } catch {
        // Ignore.
      }
    }
    throw new Error(
      startup.error || 'Could not connect to default Chrome WebSocket'
    );
  }

  const record: BridgeRecord = {
    pid: child.pid,
    listenPort,
    upstreamWsUrl,
    family,
    startedAt: Date.now(),
  };
  writeFileSync(file, JSON.stringify(record), { mode: 0o600 });
  return {
    wsUrl: `ws://127.0.0.1:${listenPort}/devtools/browser`,
    browser: startup.browser ?? 'Chrome',
    reused: false,
    pid: child.pid,
  };
}

// ---------------- Daemon implementation ----------------

type UpstreamPending = {
  resolve: (result: Record<string, unknown>) => void;
  reject: (error: Error) => void;
};

type ClientState = {
  peer: Peer;
  rootSessionId?: string;
  childSessions: Set<string>;
};

type ClientRoute = {
  client: ClientState;
  clientId: unknown;
};

type CdpWireMessage = {
  id?: unknown;
  method?: unknown;
  params?: Record<string, unknown>;
  result?: Record<string, unknown>;
  error?: { message?: string; code?: number };
  sessionId?: unknown;
};

function findCachedProtocolJson(): string | null {
  try {
    const dir = join(packageTmpDir(octocodeOutputBase()), 'protocol');
    if (!existsSync(dir)) return null;
    const files = readdirSync(dir).filter(f => f.endsWith('.json'));
    if (!files.length) return null;
    return readFileSync(join(dir, files[0]), 'utf8');
  } catch {
    return null;
  }
}

async function runDaemon(listenPort: number, upstreamWsUrl: string) {
  const upstream = new WebSocket(upstreamWsUrl);
  await new Promise<void>((resolveOpen, rejectOpen) => {
    upstream.addEventListener('open', () => resolveOpen(), { once: true });
    upstream.addEventListener(
      'error',
      () =>
        rejectOpen(
          new Error(`Could not connect to default Chrome at ${upstreamWsUrl}`)
        ),
      { once: true }
    );
  });

  let nextId = 1;
  const internalPending = new Map<number, UpstreamPending>();
  const clientRoutes = new Map<number, ClientRoute>();
  const clients = new Set<ClientState>();

  const sendUpstream = (
    method: string,
    params: Record<string, unknown> = {},
    sessionId?: string
  ): Promise<Record<string, unknown>> =>
    new Promise((resolveCall, rejectCall) => {
      const id = nextId++;
      internalPending.set(id, { resolve: resolveCall, reject: rejectCall });
      try {
        upstream.send(
          JSON.stringify({
            id,
            method,
            params,
            ...(sessionId ? { sessionId } : {}),
          })
        );
      } catch (e) {
        internalPending.delete(id);
        rejectCall(e instanceof Error ? e : new Error(String(e)));
      }
    });

  upstream.addEventListener('message', event => {
    let msg: CdpWireMessage;
    try {
      const raw =
        typeof event.data === 'string'
          ? event.data
          : Buffer.from(event.data as ArrayBuffer).toString('utf8');
      msg = JSON.parse(raw) as CdpWireMessage;
    } catch {
      return;
    }
    if (typeof msg.id === 'number') {
      const internal = internalPending.get(msg.id);
      if (internal) {
        internalPending.delete(msg.id);
        if (msg.error)
          internal.reject(
            new Error(msg.error.message || JSON.stringify(msg.error))
          );
        else internal.resolve(msg.result ?? {});
        return;
      }
      const route = clientRoutes.get(msg.id);
      if (route) {
        clientRoutes.delete(msg.id);
        const { client, clientId } = route;
        if (typeof msg.result?.sessionId === 'string' && client.rootSessionId) {
          client.childSessions.add(msg.result.sessionId);
        }
        const reply: Record<string, unknown> = {
          id: clientId,
          ...(msg.error ? { error: msg.error } : { result: msg.result ?? {} }),
        };
        if (
          typeof msg.sessionId === 'string' &&
          msg.sessionId !== client.rootSessionId
        ) {
          reply.sessionId = msg.sessionId;
        }
        route.client.peer.send(JSON.stringify(reply));
      }
      return;
    }
    if (typeof msg.method === 'string') {
      const evSession =
        typeof msg.sessionId === 'string' ? msg.sessionId : undefined;
      for (const client of clients) {
        if (!client.rootSessionId) {
          // Browser-level WebSocket client receives everything as-is.
          client.peer.send(JSON.stringify(msg));
          continue;
        }
        if (
          msg.method === 'Target.attachedToTarget' &&
          evSession === client.rootSessionId &&
          typeof msg.params?.sessionId === 'string'
        ) {
          client.childSessions.add(msg.params.sessionId);
        }
        if (evSession === client.rootSessionId) {
          client.peer.send(
            JSON.stringify({ method: msg.method, params: msg.params ?? {} })
          );
        } else if (evSession && client.childSessions.has(evSession)) {
          client.peer.send(
            JSON.stringify({
              method: msg.method,
              params: msg.params ?? {},
              sessionId: evSession,
            })
          );
        }
      }
    }
  });

  // Trigger Chrome's "Allow remote debugging?" consent prompt immediately and verify version.
  const versionInfo = await sendUpstream('Browser.getVersion', {});

  const sendJson = (res: ServerResponse, status: number, body: unknown) => {
    const text = typeof body === 'string' ? body : JSON.stringify(body);
    res.writeHead(status, {
      'content-type':
        typeof body === 'string'
          ? 'text/plain; charset=utf-8'
          : 'application/json',
    });
    res.end(text);
  };

  const handleHttp = async (req: IncomingMessage, res: ServerResponse) => {
    if (!hostAllowed(req.headers.host)) {
      sendJson(res, 403, 'Forbidden');
      return;
    }
    const rawUrl = req.url ?? '/';
    const [pathname, search = ''] = rawUrl.split('?');
    try {
      if (pathname === '/json/version') {
        const v = await sendUpstream('Browser.getVersion', {});
        sendJson(res, 200, {
          Browser: v.product ?? versionInfo.product ?? 'Chrome',
          'Protocol-Version': v.protocolVersion ?? '1.3',
          'User-Agent': v.userAgent ?? '',
          'V8-Version': v.jsVersion ?? '',
          webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/browser`,
        });
        return;
      }
      if (pathname === '/json' || pathname === '/json/list') {
        const { targetInfos = [] } = (await sendUpstream(
          'Target.getTargets',
          {}
        )) as { targetInfos?: Record<string, unknown>[] };
        const list = targetInfos
          .filter(t => t.type !== 'browser')
          .map(t => {
            const id = typeof t.targetId === 'string' ? t.targetId : '';
            return {
              id,
              targetId: id,
              type: t.type ?? 'page',
              ...(typeof t.subtype === 'string' && t.subtype
                ? { subtype: t.subtype }
                : {}),
              title: t.title ?? '',
              url: t.url ?? '',
              attached: Boolean(t.attached),
              ...(t.browserContextId
                ? { browserContextId: t.browserContextId }
                : {}),
              ...(t.parentId ? { parentId: t.parentId } : {}),
              ...(t.openerId ? { openerId: t.openerId } : {}),
              webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${id}`,
            };
          });
        sendJson(res, 200, list);
        return;
      }
      if (pathname === '/json/new') {
        const targetUrl = search ? decodeURIComponent(search) : 'about:blank';
        const created = await sendUpstream('Target.createTarget', {
          url: targetUrl || 'about:blank',
        });
        const id = typeof created.targetId === 'string' ? created.targetId : '';
        sendJson(res, 200, {
          id,
          targetId: id,
          type: 'page',
          title: '',
          url: targetUrl || 'about:blank',
          webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${id}`,
        });
        return;
      }
      if (pathname.startsWith('/json/close/')) {
        const targetId = decodeURIComponent(
          pathname.slice('/json/close/'.length)
        );
        await sendUpstream('Target.closeTarget', { targetId });
        sendJson(res, 200, 'Target is closing');
        return;
      }
      if (pathname.startsWith('/json/activate/')) {
        const targetId = decodeURIComponent(
          pathname.slice('/json/activate/'.length)
        );
        await sendUpstream('Target.activateTarget', { targetId });
        sendJson(res, 200, 'Target activated');
        return;
      }
      if (pathname === '/json/protocol') {
        const cached = findCachedProtocolJson();
        if (cached) {
          res.writeHead(200, { 'content-type': 'application/json' });
          res.end(cached);
          return;
        }
      }
      sendJson(res, 404, { error: 'Not found' });
    } catch (e) {
      sendJson(res, 502, { error: errorMessage(e) });
    }
  };

  const server = createServer((req, res) => {
    void handleHttp(req, res);
  });

  server.on('upgrade', (req, socket, head) => {
    if (!hostAllowed(req.headers.host) || !originAllowed(req.headers.origin)) {
      socket.destroy();
      return;
    }
    const pathname = (req.url ?? '/').split('?')[0];
    const isBrowser =
      pathname === '/devtools/browser' ||
      pathname.startsWith('/devtools/browser/');
    const pagePrefix = '/devtools/page/';
    const targetId = pathname.startsWith(pagePrefix)
      ? decodeURIComponent(pathname.slice(pagePrefix.length))
      : undefined;
    if (!isBrowser && !targetId) {
      socket.destroy();
      return;
    }

    void (async () => {
      let rootSessionId: string | undefined;
      if (targetId) {
        try {
          const attached = await sendUpstream('Target.attachToTarget', {
            targetId,
            flatten: true,
          });
          rootSessionId =
            typeof attached.sessionId === 'string'
              ? attached.sessionId
              : undefined;
          if (!rootSessionId) {
            socket.destroy();
            return;
          }
        } catch {
          socket.destroy();
          return;
        }
      }

      const clientState: ClientState = {
        peer: null as unknown as Peer,
        rootSessionId,
        childSessions: new Set(),
      };
      const peer = acceptWebSocket(req, socket, head, {
        message(text: string) {
          let msg: CdpWireMessage;
          try {
            msg = JSON.parse(text) as CdpWireMessage;
          } catch {
            return;
          }
          if (msg.method === 'Browser.close') {
            clientState.peer?.send(
              JSON.stringify({
                id: msg.id,
                error: {
                  code: -32000,
                  message:
                    "Refusing Browser.close on the user's default Chrome; run cleanup to stop the local bridge instead.",
                },
              })
            );
            return;
          }
          const upId = nextId++;
          clientRoutes.set(upId, { client: clientState, clientId: msg.id });
          const effectiveSession =
            typeof msg.sessionId === 'string'
              ? msg.sessionId
              : clientState.rootSessionId;
          try {
            upstream.send(
              JSON.stringify({
                id: upId,
                method: msg.method,
                params: msg.params ?? {},
                ...(effectiveSession ? { sessionId: effectiveSession } : {}),
              })
            );
          } catch {
            clientRoutes.delete(upId);
          }
        },
        close() {
          clients.delete(clientState);
          for (const [upId, route] of clientRoutes) {
            if (route.client === clientState) clientRoutes.delete(upId);
          }
          if (clientState.rootSessionId) {
            void sendUpstream('Target.detachFromTarget', {
              sessionId: clientState.rootSessionId,
            }).catch(() => {});
          }
        },
      });
      if (!peer) {
        if (rootSessionId) {
          void sendUpstream('Target.detachFromTarget', {
            sessionId: rootSessionId,
          }).catch(() => {});
        }
        return;
      }
      clientState.peer = peer;
      clients.add(clientState);
    })();
  });

  await new Promise<void>((resolveListen, rejectListen) => {
    server.once('error', rejectListen);
    server.listen(
      { port: listenPort, host: '127.0.0.1', exclusive: true },
      () => {
        server.off('error', rejectListen);
        resolveListen();
      }
    );
  });

  const shutdown = () => {
    for (const client of clients) {
      client.peer.close(1001);
    }
    clients.clear();
    server.close();
    try {
      upstream.close();
    } catch {
      // Ignore.
    }
    process.exit(0);
  };

  upstream.addEventListener('close', shutdown);
  process.on('SIGTERM', shutdown);
  process.on('SIGINT', shutdown);

  process.stdout.write(
    `${JSON.stringify({
      ok: true,
      browser:
        typeof versionInfo.product === 'string'
          ? versionInfo.product
          : 'Chrome',
      listenPort,
    })}\n`
  );
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const { getArg, hasFlag } = flagArgs(process.argv.slice(2));
  if (hasFlag('--daemon')) {
    const port = Number(getArg('--listen-port', '9222'));
    const ws = getArg('--upstream-ws', '');
    runDaemon(port, ws).catch(e => {
      process.stderr.write(`${errorMessage(e)}\n`);
      process.exit(1);
    });
  }
}
