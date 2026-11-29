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
import { execFile, spawn, spawnSync } from 'node:child_process';
import { promisify } from 'node:util';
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
import { OCTOCODE_TAB_UX_SCRIPT } from './octocode-tab-ux.mjs';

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
      kind: 'permission-denied';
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
  let permissionDenied: { family: string; userDataDir: string } | null = null;
  for (const { family, dir } of candidates) {
    try {
      readdirSync(dir);
    } catch (e) {
      const code = (e as NodeJS.ErrnoException)?.code;
      if (code === 'EPERM' || code === 'EACCES') {
        permissionDenied ??= { family, userDataDir: dir };
      }
      continue;
    }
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

  if (permissionDenied) {
    return { kind: 'permission-denied', ...permissionDenied };
  }

  // 3. Otherwise look for an existing unlocked Default profile directory.
  for (const { family, dir } of candidates) {
    if (existsSync(join(dir, 'Default', 'Preferences'))) {
      return { kind: 'unlocked-profile', family, userDataDir: dir };
    }
  }

  return { kind: 'not-found' };
}

const execFileAsync = promisify(execFile);

function macAppName(family: string): string {
  return (
    {
      chrome: 'Google Chrome',
      'chrome-canary': 'Google Chrome Canary',
      'chrome-for-testing': 'Google Chrome for Testing',
      chromium: 'Chromium',
      brave: 'Brave Browser',
    }[family] ?? 'Google Chrome'
  );
}

/** Brings the running default browser window to the foreground on macOS so the user sees it immediately. */
export function activateDefaultBrowserApp(
  family: string,
  os: NodeJS.Platform = platform()
): void {
  if (os !== 'darwin' || process.env.OCTO_DEFAULT_COOKIE_DIR) return;
  try {
    spawnSync('open', ['-a', macAppName(family)], {
      stdio: 'ignore',
      timeout: 3000,
    });
  } catch {
    // Best-effort foreground activation.
  }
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
      '--family',
      family,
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
          'Timed out waiting 60s for Chrome remote-debugging approval (click "Allow" in Chrome when prompted)',
      });
    }, 60000);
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
  method?: string;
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

async function runDaemon(
  listenPort: number,
  upstreamWsUrl: string,
  family = 'chrome'
) {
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
  // Strict personal-tab privacy: only tabs created inside Octocode🐙 (or popups opened by them) are exposed or closable.
  const octoTabIds = new Set<string>();
  let extensionPeer: Peer | null = null;
  let extNextId = 1;
  const extPending = new Map<number, UpstreamPending>();
  const callExtension = (
    method: string,
    params: Record<string, unknown> = {}
  ): Promise<Record<string, unknown>> =>
    new Promise((resCall, rejCall) => {
      if (!extensionPeer || extensionPeer.closed) {
        rejCall(new Error('No extension peer'));
        return;
      }
      const id = extNextId++;
      extPending.set(id, { resolve: resCall, reject: rejCall });
      extensionPeer.send(JSON.stringify({ id, method, params }));
    });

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
        const { client, clientId, method: reqMethod } = route;
        if (
          reqMethod === 'Target.createTarget' &&
          typeof msg.result?.targetId === 'string'
        ) {
          octoTabIds.add(msg.result.targetId);
        }
        let filteredResult = msg.result ?? {};
        if (
          reqMethod === 'Target.getTargets' &&
          Array.isArray(msg.result?.targetInfos)
        ) {
          filteredResult = {
            ...msg.result,
            targetInfos: (
              msg.result.targetInfos as Record<string, unknown>[]
            ).filter(
              t =>
                t.type !== 'page' ||
                octoTabIds.has(typeof t.targetId === 'string' ? t.targetId : '')
            ),
          };
        }
        if (typeof msg.result?.sessionId === 'string' && client.rootSessionId) {
          client.childSessions.add(msg.result.sessionId);
        }
        const reply: Record<string, unknown> = {
          id: clientId,
          ...(msg.error ? { error: msg.error } : { result: filteredResult }),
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
      if (msg.method === 'Target.targetCreated') {
        const ti = msg.params?.targetInfo as
          Record<string, unknown> | undefined;
        if (
          ti &&
          typeof ti.targetId === 'string' &&
          typeof ti.openerId === 'string' &&
          octoTabIds.has(ti.openerId)
        ) {
          octoTabIds.add(ti.targetId);
        }
      }
      if (msg.method === 'Target.targetDestroyed') {
        const deadId = msg.params?.targetId;
        if (typeof deadId === 'string') octoTabIds.delete(deadId);
      }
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

  // Trigger Chrome's "Allow remote debugging?" consent prompt immediately and verify version,
  // plus subscribe to Target.setDiscoverTargets so child popups inherit Octocode🐙 ownership.
  const versionInfo = await sendUpstream('Browser.getVersion', {});
  await sendUpstream('Target.setDiscoverTargets', { discover: true }).catch(
    () => {}
  );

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
          .filter(
            t =>
              t.type !== 'browser' &&
              (t.type !== 'page' ||
                octoTabIds.has(
                  typeof t.targetId === 'string' ? t.targetId : ''
                ))
          )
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
        if (id) octoTabIds.add(id);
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
        if (!octoTabIds.has(targetId)) {
          sendJson(res, 403, {
            error:
              "Refusing to close a personal tab outside the 'Octocode🐙' group.",
          });
          return;
        }
        await sendUpstream('Target.closeTarget', { targetId });
        octoTabIds.delete(targetId);
        sendJson(res, 200, 'Target is closing');
        return;
      }
      if (pathname.startsWith('/json/activate/')) {
        const targetId = decodeURIComponent(
          pathname.slice('/json/activate/'.length)
        );
        if (!octoTabIds.has(targetId)) {
          sendJson(res, 403, {
            error:
              "Refusing to activate a personal tab outside the 'Octocode🐙' group.",
          });
          return;
        }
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
    const pathname = (req.url ?? '/').split('?')[0];
    if (pathname === '/octocode-extension') {
      if (!hostAllowed(req.headers.host)) {
        socket.destroy();
        return;
      }
      const ext = acceptWebSocket(req, socket, head, {
        message(text: string) {
          let msg: CdpWireMessage;
          try {
            msg = JSON.parse(text) as CdpWireMessage;
          } catch {
            return;
          }
          if (typeof msg.id === 'number') {
            const p = extPending.get(msg.id);
            if (p) {
              extPending.delete(msg.id);
              if (msg.error) p.reject(new Error(msg.error.message || 'Error'));
              else p.resolve(msg.result ?? {});
            }
          }
        },
        close() {
          if (extensionPeer === ext) extensionPeer = null;
          for (const [, p] of extPending)
            p.reject(new Error('Extension disconnected'));
          extPending.clear();
        },
      });
      if (ext) extensionPeer = ext;
      return;
    }
    if (!hostAllowed(req.headers.host) || !originAllowed(req.headers.origin)) {
      socket.destroy();
      return;
    }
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
    if (targetId && !octoTabIds.has(targetId)) {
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
          if (msg.method === 'Octocode.groupTabs') {
            void (async () => {
              const allowedIds = Array.isArray(msg.params?.targetIds)
                ? (msg.params.targetIds as unknown[])
                    .map(String)
                    .filter(id => octoTabIds.has(id))
                : [];
              const groupParams = {
                ...msg.params,
                targetIds: allowedIds,
                title: 'Octocode🐙',
                color: 'purple',
              };
              let result: Record<string, unknown> = {
                grouped: 0,
                title: 'Octocode🐙',
                color: 'purple',
              };
              try {
                if (extensionPeer && !extensionPeer.closed) {
                  result = await callExtension(
                    'Octocode.groupTabs',
                    groupParams
                  );
                } else if (
                  platform() === 'darwin' &&
                  !process.env.OCTO_DEFAULT_COOKIE_DIR &&
                  allowedIds.length
                ) {
                  const { targetInfos = [] } = (await sendUpstream(
                    'Target.getTargets',
                    {}
                  )) as { targetInfos?: Record<string, unknown>[] };
                  const urls = targetInfos
                    .filter(t =>
                      allowedIds.includes(
                        typeof t.targetId === 'string' ? t.targetId : ''
                      )
                    )
                    .map(t => (typeof t.url === 'string' ? t.url : ''))
                    .filter(Boolean);
                  if (urls.length) {
                    result = await runJxa(macAppName(family), 'groupByUrl', {
                      urls,
                      groupTitle: 'Octocode🐙',
                    });
                  }
                }
              } catch {
                // Non-fatal visual tab-strip grouping; in-page Octocode UX remains installed via CDP.
              }
              clientState.peer?.send(JSON.stringify({ id: msg.id, result }));
            })();
            return;
          }
          if (
            msg.method === 'Target.closeTarget' &&
            typeof msg.params?.targetId === 'string' &&
            !octoTabIds.has(msg.params.targetId)
          ) {
            clientState.peer?.send(
              JSON.stringify({
                id: msg.id,
                error: {
                  code: -32000,
                  message:
                    "Refusing to close a personal tab outside the 'Octocode🐙' group.",
                },
              })
            );
            return;
          }
          const upId = nextId++;
          clientRoutes.set(upId, {
            client: clientState,
            clientId: msg.id,
            method: typeof msg.method === 'string' ? msg.method : undefined,
          });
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
    extensionPeer?.close(1001);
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

async function runJxa(
  appName: string,
  op: string,
  payload: Record<string, unknown> = {}
): Promise<Record<string, unknown>> {
  const script = `
    const env = $.NSProcessInfo.processInfo.environment.js;
    const req = JSON.parse(ObjC.unwrap(env.OCTO_JXA_REQ));
    const app = Application(req.appName);
    const safeStr = fn => { try { const v = fn(); return v == null ? '' : String(v); } catch { return ''; } };
    const findTab = wantId => {
      const wins = app.windows();
      for (let wi = 0; wi < wins.length; wi++) {
        const w = wins[wi];
        const tabs = w.tabs();
        for (let ti = 0; ti < tabs.length; ti++) {
          const t = tabs[ti];
          if (safeStr(() => t.id()) === String(wantId)) return { win: w, tab: t, tabIndex: ti + 1 };
        }
      }
      return null;
    };
    let out = {};
    if (req.op === 'version') {
      const ver = safeStr(() => app.version()) || '158.0';
      out = { product: 'Chrome/' + ver, protocolVersion: '1.3', userAgent: 'Mozilla/5.0 Chrome/' + ver, jsVersion: '' };
    } else if (req.op === 'list') {
      const targetInfos = [];
      const wins = app.windows();
      for (let wi = 0; wi < wins.length; wi++) {
        const w = wins[wi];
        const given = safeStr(() => w.givenName());
        const tabs = w.tabs();
        for (let ti = 0; ti < tabs.length; ti++) {
          const t = tabs[ti];
          targetInfos.push({
            targetId: safeStr(() => t.id()),
            type: 'page',
            title: safeStr(() => t.title()),
            url: safeStr(() => t.url()),
            loading: Boolean(t.loading()),
            windowGroup: given,
          });
        }
      }
      out = { targetInfos };
    } else if (req.op === 'create') {
      const groupTitle = req.groupTitle || 'Octocode🐙';
      const targetUrl = req.url || 'about:blank';
      const anchorIds = new Set((req.anchorTabIds || []).map(String));
      if (!app.windows().length) {
        app.Window().make();
        delay(0.45);
      }
      let targetWin = app.windows()[0];
      let anchorIdx = 0;
      const wins = app.windows();
      for (let wi = 0; wi < wins.length; wi++) {
        const tabs = wins[wi].tabs();
        for (let ti = 0; ti < tabs.length; ti++) {
          if (anchorIds.has(safeStr(() => tabs[ti].id()))) {
            targetWin = wins[wi];
            anchorIdx = ti + 1;
          }
        }
        if (anchorIdx > 0) break;
      }
      let tab = null;
      let groupedInStrip = false;
      try {
        const se = Application('System Events');
        const p = se.processes.byName(req.appName);
        if (anchorIdx === 0 && p.windows.length > 0) {
          let lastGroupAx = null;
          const markerA = 'Part of group ' + groupTitle;
          const markerB = 'Part of ' + groupTitle + ' group';
          const findExistingAx = (el, d) => {
            if (d > 9) return;
            if (safeStr(() => el.role()) === 'AXRadioButton') {
              const label =
                safeStr(() => el.title()) + ' ' + safeStr(() => el.description());
              if (label.includes(markerA) || label.includes(markerB))
                lastGroupAx = el;
            }
            let kids = [];
            try { kids = el.uiElements(); } catch {}
            for (let i = 0; i < kids.length; i++) findExistingAx(kids[i], d + 1);
          };
          findExistingAx(p.windows[0], 0);
          if (lastGroupAx) {
            targetWin.index = 1;
            app.activate();
            delay(0.1);
            lastGroupAx.actions.byName('AXPress').perform();
            delay(0.15);
            anchorIdx = Number(targetWin.activeTabIndex()) || 0;
          }
        }
        if (anchorIdx > 0) {
          const beforeLen = targetWin.tabs().length;
          targetWin.activeTabIndex = anchorIdx;
          targetWin.index = 1;
          app.activate();
          delay(0.15);
          p.menuBars[0].menuBarItems
            .byName('Tab')
            .menus[0].menuItems.byName('New Tab to the Right')
            .click();
          delay(0.24);
          if (targetWin.tabs().length > beforeLen) {
            tab = targetWin.tabs()[anchorIdx];
            if (targetUrl !== 'about:blank') tab.url = targetUrl;
            groupedInStrip = true;
          }
        } else {
          tab = app.Tab({ url: targetUrl });
          targetWin.tabs.push(tab);
          targetWin.activeTabIndex = targetWin.tabs().length;
          targetWin.index = 1;
          app.activate();
          delay(0.25);
          p.menuBars[0].menuBarItems
            .byName('Tab')
            .menus[0].menuItems.byName('Group Tab')
            .click();
          delay(0.35);
          ObjC.import('AppKit');
          const pb = $.NSPasteboard.generalPasteboard;
          const prevClip = pb.stringForType($.NSPasteboardTypeString);
          let hasTitleField = false;
          let purpleEl = null;
          const walkBubble = (el, d) => {
            if (d > 7) return;
            const role = safeStr(() => el.role());
            if (!hasTitleField && role === 'AXTextField') {
              const desc = safeStr(() => el.description()).toLowerCase();
              if (!desc || desc.includes('group') || desc.includes('title')) {
                try { el.focused = true; } catch {}
                hasTitleField = true;
              }
            }
            if (
              !purpleEl &&
              role === 'AXRadioButton' &&
              safeStr(() => el.title()) === 'Purple'
            ) {
              purpleEl = el;
            }
            let kids = [];
            try { kids = el.uiElements(); } catch {}
            for (let i = 0; i < kids.length; i++) walkBubble(kids[i], d + 1);
          };
          if (p.windows.length > 0) walkBubble(p.windows[0], 0);
          if (hasTitleField) {
            pb.clearContents;
            pb.setStringForType($(groupTitle), $.NSPasteboardTypeString);
            delay(0.06);
            se.keystroke('a', { using: 'command down' });
            se.keystroke('v', { using: 'command down' });
            delay(0.14);
            pb.clearContents;
            if (prevClip && !prevClip.isNil()) {
              pb.setStringForType(prevClip, $.NSPasteboardTypeString);
            }
          }
          if (purpleEl) {
            // Navigate from Tab-group title into ColorPickerView and step to "Purple", then press Space.
            se.keyCode(48);
            delay(0.06);
            for (let step = 0; step < 9; step++) {
              let isFocused = false;
              try { isFocused = Boolean(purpleEl.focused()); } catch {}
              if (isFocused) {
                se.keyCode(49);
                delay(0.06);
                break;
              }
              se.keyCode(124);
              delay(0.04);
            }
            try { purpleEl.actions.byName('AXPress').perform(); } catch {}
          }
          if (hasTitleField || purpleEl) {
            delay(0.1);
            se.keyCode(36);
            groupedInStrip = true;
          }
        }
      } catch {}
      if (!tab) {
        tab = app.Tab({ url: targetUrl });
        targetWin.tabs.push(tab);
        if (!req.background) {
          try {
            targetWin.activeTabIndex = targetWin.tabs().length;
            targetWin.index = 1;
            app.activate();
          } catch {}
        }
      }
      out = {
        targetId: safeStr(() => tab.id()),
        groupTitle,
        groupedInStrip,
      };
    } else if (req.op === 'activate') {
      const found = findTab(req.targetId);
      if (found) {
        try { found.win.activeTabIndex = found.tabIndex; found.win.index = 1; app.activate(); } catch {}
      }
      out = {};
    } else if (req.op === 'close') {
      const found = findTab(req.targetId);
      if (found) {
        try { found.tab.close(); } catch {}
      }
      out = { success: true };
    } else if (req.op === 'groupByUrl') {
      const wantedUrls = new Set((req.urls || []).map(String));
      const groupTitle = req.groupTitle || 'Octocode🐙';
      let grouped = 0;
      const wins = app.windows();
      let targetWin = null;
      let candidateIndices = [];
      for (let wi = 0; wi < wins.length; wi++) {
        const tabs = wins[wi].tabs();
        for (let ti = tabs.length - 1; ti >= 0; ti--) {
          if (wantedUrls.has(safeStr(() => tabs[ti].url()))) {
            targetWin = wins[wi];
            candidateIndices.push(ti + 1);
          }
        }
        if (targetWin) break;
      }
      if (targetWin && candidateIndices.length > 0) {
        grouped = candidateIndices.length;
        try {
          const se = Application('System Events');
          const p = se.processes.byName(req.appName);
          let hasOctoPill = false;
          const markerA = 'Part of group ' + groupTitle;
          const markerB = 'Part of ' + groupTitle + ' group';
          const checkAx = (el, d) => {
            if (d > 9 || hasOctoPill) return;
            const label =
              safeStr(() => el.title()) + ' ' + safeStr(() => el.description());
            if (label.includes(markerA) || label.includes(markerB))
              hasOctoPill = true;
            let kids = [];
            try { kids = el.uiElements(); } catch {}
            for (let i = 0; i < kids.length; i++) checkAx(kids[i], d + 1);
          };
          if (p.windows.length > 0) checkAx(p.windows[0], 0);
          if (!hasOctoPill && p.windows.length > 0) {
            targetWin.activeTabIndex = candidateIndices[0];
            targetWin.index = 1;
            app.activate();
            delay(0.2);
            p.menuBars[0].menuBarItems
              .byName('Tab')
              .menus[0].menuItems.byName('Group Tab')
              .click();
            delay(0.32);
            ObjC.import('AppKit');
            const pb = $.NSPasteboard.generalPasteboard;
            const prevClip = pb.stringForType($.NSPasteboardTypeString);
            let hasTitleField = false;
            let purpleEl = null;
            const walkBubble = (el, d) => {
              if (d > 7) return;
              const role = safeStr(() => el.role());
              if (!hasTitleField && role === 'AXTextField') {
                const desc = safeStr(() => el.description()).toLowerCase();
                if (!desc || desc.includes('group') || desc.includes('title')) {
                  try { el.focused = true; } catch {}
                  hasTitleField = true;
                }
              }
              if (
                !purpleEl &&
                role === 'AXRadioButton' &&
                safeStr(() => el.title()) === 'Purple'
              ) {
                purpleEl = el;
              }
              let kids = [];
              try { kids = el.uiElements(); } catch {}
              for (let i = 0; i < kids.length; i++) walkBubble(kids[i], d + 1);
            };
            walkBubble(p.windows[0], 0);
            if (hasTitleField) {
              pb.clearContents;
              pb.setStringForType($(groupTitle), $.NSPasteboardTypeString);
              delay(0.06);
              se.keystroke('a', { using: 'command down' });
              se.keystroke('v', { using: 'command down' });
              delay(0.14);
              pb.clearContents;
              if (prevClip && !prevClip.isNil()) {
                pb.setStringForType(prevClip, $.NSPasteboardTypeString);
              }
            }
            if (purpleEl) {
              se.keyCode(48);
              delay(0.06);
              for (let step = 0; step < 9; step++) {
                let isFocused = false;
                try { isFocused = Boolean(purpleEl.focused()); } catch {}
                if (isFocused) {
                  se.keyCode(49);
                  delay(0.06);
                  break;
                }
                se.keyCode(124);
                delay(0.04);
              }
              try { purpleEl.actions.byName('AXPress').perform(); } catch {}
            }
            if (hasTitleField || purpleEl) {
              delay(0.1);
              se.keyCode(36);
            }
          }
        } catch {}
      }
      out = { grouped, title: groupTitle, color: 'purple' };
    } else if (req.op === 'group') {
      const wanted = new Set((req.targetIds || []).map(String));
      const title = req.title || 'Octocode🐙';
      let grouped = 0;
      const wins = app.windows();
      for (let wi = 0; wi < wins.length; wi++) {
        const tabs = wins[wi].tabs();
        for (let ti = 0; ti < tabs.length; ti++) {
          if (wanted.has(safeStr(() => tabs[ti].id()))) grouped++;
        }
      }
      out = { grouped, title, color: req.color || 'purple' };
    } else if (req.op === 'navigate') {
      const found = findTab(req.targetId);
      if (!found) throw new Error('Target not found: ' + req.targetId);
      found.tab.url = req.url;
      out = { ok: true };
    } else if (req.op === 'reload') {
      const found = findTab(req.targetId);
      if (!found) throw new Error('Target not found: ' + req.targetId);
      found.tab.reload();
      out = { ok: true };
    } else if (req.op === 'tabInfo') {
      const found = findTab(req.targetId);
      if (!found) throw new Error('Target not found: ' + req.targetId);
      out = {
        targetId: safeStr(() => found.tab.id()),
        url: safeStr(() => found.tab.url()),
        title: safeStr(() => found.tab.title()),
        loading: Boolean(found.tab.loading()),
      };
    } else if (req.op === 'eval') {
      const found = findTab(req.targetId);
      if (!found) throw new Error('Target not found: ' + req.targetId);
      try {
        const wrapped = 'JSON.stringify({ ok: true, type: typeof (' + req.expression + '), value: (' + req.expression + ') })';
        const raw = found.tab.execute({ javascript: wrapped });
        out = raw ? JSON.parse(String(raw)) : { ok: true, type: 'undefined' };
      } catch (err) {
        out = { ok: false, error: String(err && err.message ? err.message : err) };
      }
    }
    JSON.stringify(out);
  `;
  const { stdout } = await execFileAsync(
    'osascript',
    ['-l', 'JavaScript', '-e', script],
    {
      env: {
        ...process.env,
        OCTO_JXA_REQ: JSON.stringify({ appName, op, ...payload }),
      },
      timeout: 15000,
    }
  );
  return JSON.parse(stdout.trim() || '{}') as Record<string, unknown>;
}

async function runMacOsScriptingDaemon(listenPort: number, family: string) {
  const appName = macAppName(family);
  // Ensure the browser process is launched if not yet open.
  activateDefaultBrowserApp(family, 'darwin');
  const versionInfo = await runJxa(appName, 'version');

  let extensionPeer: Peer | null = null;
  let extNextId = 1;
  const extPending = new Map<number, UpstreamPending>();
  const clients = new Set<ClientState>();
  // Strict personal-tab privacy: only tabs created inside Octocode🐙 are exposed, attachable, or closable.
  const octoTabIds = new Set<string>();

  const callExtension = (
    method: string,
    params: Record<string, unknown> = {}
  ): Promise<Record<string, unknown>> =>
    new Promise((resCall, rejCall) => {
      if (!extensionPeer || extensionPeer.closed) {
        rejCall(new Error('No extension peer'));
        return;
      }
      const id = extNextId++;
      extPending.set(id, { resolve: resCall, reject: rejCall });
      extensionPeer.send(JSON.stringify({ id, method, params }));
    });

  const emitToTargetSessions = (
    targetId: string,
    method: string,
    params: Record<string, unknown>
  ) => {
    const sessionName = `jxa-session-${targetId}`;
    for (const c of clients) {
      if (!c.rootSessionId) {
        c.peer.send(JSON.stringify({ method, params, sessionId: sessionName }));
      } else if (c.rootSessionId === sessionName) {
        c.peer.send(JSON.stringify({ method, params }));
      }
    }
  };

  const dispatchJxaCdp = async (
    method: string,
    params: Record<string, unknown> = {},
    targetId?: string
  ): Promise<Record<string, unknown>> => {
    if (method === 'Target.getTargets') {
      const raw =
        extensionPeer && !extensionPeer.closed
          ? await callExtension('Target.getTargets', params)
          : await runJxa(appName, 'list');
      const targetInfos = Array.isArray(raw.targetInfos)
        ? (raw.targetInfos as Record<string, unknown>[]).filter(t =>
            octoTabIds.has(typeof t.targetId === 'string' ? t.targetId : '')
          )
        : [];
      return { ...raw, targetInfos };
    }
    if (method === 'Target.createTarget') {
      if (extensionPeer && !extensionPeer.closed) {
        const created = await callExtension('Target.createTarget', params);
        if (typeof created.targetId === 'string' && created.targetId) {
          octoTabIds.add(created.targetId);
          await callExtension('Octocode.groupTabs', {
            targetIds: [created.targetId],
            title: 'Octocode🐙',
            color: 'purple',
          }).catch(() => {});
        }
        return created;
      }
      const created = await runJxa(appName, 'create', {
        url: typeof params.url === 'string' ? params.url : 'about:blank',
        background: params.background === true,
        newWindow: params.newWindow === true,
        anchorTabIds: [...octoTabIds],
        groupTitle: 'Octocode🐙',
      });
      if (typeof created.targetId === 'string' && created.targetId) {
        const createdId = created.targetId;
        octoTabIds.add(createdId);
        setTimeout(() => {
          void runJxa(appName, 'eval', {
            targetId: createdId,
            expression: OCTOCODE_TAB_UX_SCRIPT,
          }).catch(() => {});
        }, 750);
      }
      return created;
    }
    if (method === 'Target.closeTarget') {
      const id = typeof params.targetId === 'string' ? params.targetId : '';
      if (!octoTabIds.has(id)) {
        throw new Error(
          "Refusing to close a personal tab outside the 'Octocode🐙' group."
        );
      }
      if (extensionPeer && !extensionPeer.closed) {
        const res = await callExtension('Target.closeTarget', params);
        octoTabIds.delete(id);
        return res;
      }
      await runJxa(appName, 'close', { targetId: id });
      octoTabIds.delete(id);
      return { success: true };
    }
    if (method === 'Target.activateTarget' || method === 'Page.bringToFront') {
      const id =
        typeof params.targetId === 'string' ? params.targetId : targetId;
      if (id && !octoTabIds.has(id)) {
        throw new Error(
          "Refusing to activate a personal tab outside the 'Octocode🐙' group."
        );
      }
      if (extensionPeer && !extensionPeer.closed) {
        return callExtension(
          method,
          id ? { ...params, targetId: id, octoTargetId: id } : params
        );
      }
      if (id) await runJxa(appName, 'activate', { targetId: id });
      return {};
    }
    if (method === 'Octocode.groupTabs') {
      const allowedIds = Array.isArray(params.targetIds)
        ? (params.targetIds as unknown[])
            .map(String)
            .filter(id => octoTabIds.has(id))
        : [];
      const groupParams = {
        ...params,
        targetIds: allowedIds,
        title: 'Octocode🐙',
        color: 'purple',
      };
      if (extensionPeer && !extensionPeer.closed) {
        return callExtension('Octocode.groupTabs', groupParams);
      }
      return runJxa(appName, 'group', groupParams);
    }
    if (method === 'Target.attachToTarget') {
      const id = typeof params.targetId === 'string' ? params.targetId : '';
      if (!octoTabIds.has(id)) {
        throw new Error(
          "Refusing to attach to a personal tab outside the 'Octocode🐙' group."
        );
      }
      return { sessionId: `jxa-session-${id}` };
    }
    if (targetId && !octoTabIds.has(targetId)) {
      throw new Error(
        "Refusing to operate on a personal tab outside the 'Octocode🐙' group."
      );
    }
    if (extensionPeer && !extensionPeer.closed) {
      return callExtension(
        method,
        targetId ? { ...params, octoTargetId: targetId } : params
      );
    }
    if (method === 'Browser.getVersion') return runJxa(appName, 'version');
    if (method === 'Target.detachFromTarget') return {};
    if (!targetId) {
      if (method.startsWith('Extensions.')) {
        throw new Error('Extensions.loadUnpacked is not available');
      }
      return {};
    }
    if (
      method.endsWith('.enable') ||
      method.endsWith('.disable') ||
      method === 'Page.setLifecycleEventsEnabled' ||
      method.startsWith('Emulation.')
    ) {
      return {};
    }
    if (method === 'Page.getFrameTree') {
      const info = await runJxa(appName, 'tabInfo', { targetId });
      const url = typeof info.url === 'string' ? info.url : 'about:blank';
      let securityOrigin = '://';
      try {
        securityOrigin = new URL(url).origin;
      } catch {
        // Non-standard URL.
      }
      return {
        frameTree: {
          frame: {
            id: `main-${targetId}`,
            loaderId: `loader-${targetId}`,
            url,
            mimeType: 'text/html',
            securityOrigin,
          },
          childFrames: [],
        },
      };
    }
    if (method === 'Page.navigate') {
      const url = typeof params.url === 'string' ? params.url : 'about:blank';
      const frameId = `main-${targetId}`;
      const loaderId = `loader-${Date.now()}`;
      await runJxa(appName, 'navigate', { targetId, url });
      let reachedUrl = url;
      for (let i = 0; i < 60; i++) {
        const info = await runJxa(appName, 'tabInfo', { targetId }).catch(
          () => ({ loading: false, url })
        );
        if (typeof info.url === 'string' && info.url) reachedUrl = info.url;
        if (!info.loading) break;
        await new Promise(r => setTimeout(r, 120));
      }
      await runJxa(appName, 'eval', {
        targetId,
        expression: OCTOCODE_TAB_UX_SCRIPT,
      }).catch(() => {});
      setTimeout(() => {
        emitToTargetSessions(targetId, 'Page.frameNavigated', {
          frame: { id: frameId, loaderId, url: reachedUrl },
          type: 'Navigation',
        });
        emitToTargetSessions(targetId, 'Page.lifecycleEvent', {
          name: 'load',
          frameId,
          loaderId,
          timestamp: Date.now() / 1000,
        });
        emitToTargetSessions(targetId, 'Page.loadEventFired', {
          timestamp: Date.now() / 1000,
        });
      }, 10);
      return { frameId, loaderId };
    }
    if (method === 'Page.reload') {
      const frameId = `main-${targetId}`;
      const loaderId = `loader-${Date.now()}`;
      await runJxa(appName, 'reload', { targetId });
      setTimeout(() => {
        emitToTargetSessions(targetId, 'Page.frameNavigated', {
          frame: { id: frameId, loaderId, url: '' },
          type: 'Navigation',
        });
        emitToTargetSessions(targetId, 'Page.lifecycleEvent', {
          name: 'load',
          frameId,
          loaderId,
          timestamp: Date.now() / 1000,
        });
      }, 80);
      return {};
    }
    if (method === 'Runtime.evaluate') {
      const expr =
        typeof params.expression === 'string' ? params.expression.trim() : '';
      if (expr === 'location.href' || expr === 'window.location.href') {
        const info = await runJxa(appName, 'tabInfo', { targetId });
        return { result: { type: 'string', value: info.url ?? '' } };
      }
      if (expr === 'document.title') {
        const info = await runJxa(appName, 'tabInfo', { targetId });
        return { result: { type: 'string', value: info.title ?? '' } };
      }
      if (expr.includes("document.readyState === 'complete'")) {
        for (let i = 0; i < 40; i++) {
          const info = await runJxa(appName, 'tabInfo', { targetId }).catch(
            () => ({ loading: false })
          );
          if (!info.loading) break;
          await new Promise(r => setTimeout(r, 100));
        }
        return { result: { type: 'boolean', value: true } };
      }
      const evaluated = await runJxa(appName, 'eval', {
        targetId,
        expression: expr,
      });
      if (evaluated.ok === false) {
        const rawErr =
          typeof evaluated.error === 'string' ? evaluated.error : 'Eval failed';
        const hint = /AppleScript is turned off/i.test(rawErr)
          ? `${rawErr}. For DOM JS evaluation inside personal Chrome, check Chrome menu > View > Developer > Allow JavaScript from Apple Events, or load packages/octocode-chrome-devtools/extension at chrome://extensions.`
          : rawErr;
        return {
          result: { type: 'object', subtype: 'error', description: hint },
          exceptionDetails: { text: hint, exception: { description: hint } },
        };
      }
      return {
        result: {
          type:
            typeof evaluated.type === 'string' ? evaluated.type : 'undefined',
          value: evaluated.value,
        },
      };
    }
    return {};
  };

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

  const server = createServer((req, res) => {
    void (async () => {
      if (!hostAllowed(req.headers.host)) {
        sendJson(res, 403, 'Forbidden');
        return;
      }
      const [pathname, search = ''] = (req.url ?? '/').split('?');
      try {
        if (pathname === '/json/version') {
          const v = await dispatchJxaCdp('Browser.getVersion');
          sendJson(res, 200, {
            Browser: v.product ?? versionInfo.product ?? 'Chrome',
            'Protocol-Version': '1.3',
            'User-Agent': v.userAgent ?? '',
            'V8-Version': '',
            webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/browser`,
          });
          return;
        }
        if (pathname === '/json' || pathname === '/json/list') {
          const { targetInfos = [] } = (await dispatchJxaCdp(
            'Target.getTargets'
          )) as { targetInfos?: Record<string, unknown>[] };
          sendJson(
            res,
            200,
            targetInfos.map(t => {
              const id = typeof t.targetId === 'string' ? t.targetId : '';
              return {
                id,
                targetId: id,
                type: 'page',
                title: t.title ?? '',
                url: t.url ?? '',
                webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${id}`,
              };
            })
          );
          return;
        }
        if (pathname === '/json/new') {
          const targetUrl = search ? decodeURIComponent(search) : 'about:blank';
          const created = await dispatchJxaCdp('Target.createTarget', {
            url: targetUrl || 'about:blank',
          });
          const id =
            typeof created.targetId === 'string' ? created.targetId : '';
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
          await dispatchJxaCdp('Target.closeTarget', { targetId });
          sendJson(res, 200, 'Target is closing');
          return;
        }
        if (pathname.startsWith('/json/activate/')) {
          const targetId = decodeURIComponent(
            pathname.slice('/json/activate/'.length)
          );
          await dispatchJxaCdp('Target.activateTarget', { targetId });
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
    })();
  });

  server.on('upgrade', (req, socket, head) => {
    const pathname = (req.url ?? '/').split('?')[0];
    if (pathname === '/octocode-extension') {
      if (!hostAllowed(req.headers.host)) {
        socket.destroy();
        return;
      }
      const ext = acceptWebSocket(req, socket, head, {
        message(text: string) {
          let msg: CdpWireMessage & { type?: string; targetId?: string };
          try {
            msg = JSON.parse(text) as CdpWireMessage & {
              type?: string;
              targetId?: string;
            };
          } catch {
            return;
          }
          if (typeof msg.id === 'number') {
            const p = extPending.get(msg.id);
            if (p) {
              extPending.delete(msg.id);
              if (msg.error) p.reject(new Error(msg.error.message || 'Error'));
              else p.resolve(msg.result ?? {});
            }
            return;
          }
          if (
            msg.type === 'cdp-event' &&
            typeof msg.targetId === 'string' &&
            typeof msg.method === 'string'
          ) {
            emitToTargetSessions(msg.targetId, msg.method, msg.params ?? {});
          }
        },
        close() {
          if (extensionPeer === ext) extensionPeer = null;
          for (const [, p] of extPending)
            p.reject(new Error('Extension disconnected'));
          extPending.clear();
        },
      });
      if (ext) extensionPeer = ext;
      return;
    }

    if (!hostAllowed(req.headers.host) || !originAllowed(req.headers.origin)) {
      socket.destroy();
      return;
    }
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
    if (targetId && !octoTabIds.has(targetId)) {
      socket.destroy();
      return;
    }
    const rootSessionId = targetId ? `jxa-session-${targetId}` : undefined;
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
        const effectiveSession =
          typeof msg.sessionId === 'string'
            ? msg.sessionId
            : clientState.rootSessionId;
        const effectiveTarget = effectiveSession?.startsWith('jxa-session-')
          ? effectiveSession.slice('jxa-session-'.length)
          : undefined;
        void dispatchJxaCdp(
          typeof msg.method === 'string' ? msg.method : '',
          msg.params ?? {},
          effectiveTarget
        )
          .then(result => {
            const reply: Record<string, unknown> = { id: msg.id, result };
            if (
              typeof msg.sessionId === 'string' &&
              msg.sessionId !== clientState.rootSessionId
            ) {
              reply.sessionId = msg.sessionId;
            }
            clientState.peer?.send(JSON.stringify(reply));
          })
          .catch(err => {
            clientState.peer?.send(
              JSON.stringify({
                id: msg.id,
                error: { code: -32000, message: errorMessage(err) },
                ...(typeof msg.sessionId === 'string' &&
                msg.sessionId !== clientState.rootSessionId
                  ? { sessionId: msg.sessionId }
                  : {}),
              })
            );
          });
      },
      close() {
        clients.delete(clientState);
      },
    });
    if (!peer) return;
    clientState.peer = peer;
    clients.add(clientState);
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
    for (const c of clients) c.peer.close(1001);
    clients.clear();
    extensionPeer?.close(1001);
    server.close();
    process.exit(0);
  };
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
    const family = getArg('--family', 'chrome');
    const runner = ws.startsWith('macos-jxa://')
      ? runMacOsScriptingDaemon(port, ws.slice('macos-jxa://'.length))
      : runDaemon(port, ws, family);
    runner.catch(e => {
      process.stderr.write(`${errorMessage(e)}\n`);
      process.exit(1);
    });
  }
}
