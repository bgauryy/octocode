#!/usr/bin/env node
// Loopback HTTP + WebSocket CDP bridge for `defaultBrowser: true`:
// 1. Chrome 144+ `DevToolsActivePort` (`chrome://inspect/#remote-debugging`): one persistent upstream
//    WebSocket prompts the user once, synthesizes `/json/*` and `/devtools/page/<token>/<id>`, hides
//    personal tabs outside `'Octocode🐙'`, detaches per-call sessions cleanly, and blocks `Browser.close`.
// 2. Bundled MV3 extension (`/octocode-extension`) or zero-setup macOS JXA (`macos-jxa://`) fallback.
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import {
  createServer,
  type IncomingMessage,
  type Server,
  type ServerResponse,
} from 'node:http';
import type { Duplex } from 'node:stream';
import { platform } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFile, spawn, spawnSync } from 'node:child_process';
import { promisify } from 'node:util';
import { acceptWebSocket, type Peer } from './cdp-proxy-ws.mjs';
import { hostAllowed } from './cdp-proxy-server.mjs';
import { getProcessCommand } from './browser-process.mjs';
import {
  dataDirInUse,
  realProfileDataDir,
  type BrowserFamily,
} from './real-profile.mjs';
import { flagArgs } from './cli-flags.mjs';
import { cdpHttp, packageTmpDir, octocodeOutputBase } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';
import { OCTOCODE_TAB_UX_SCRIPT } from './octocode-tab-ux.mjs';
import {
  redactRemoteUrl,
  remoteIdentity,
  resolveRemoteWebSocket,
  scrubRemote,
} from './remote-browser.mjs';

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
  /** Redacted `scheme://host/path` of a remote browser; its URL itself is never stored. */
  remote?: string;
  token?: string;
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

/** Only a real Chrome MV3 extension (or headerless local test client) can bind `/octocode-extension`. */
export function extensionOriginAllowed(origin: string | undefined): boolean {
  return (
    origin === undefined || /^chrome-extension:\/\/[a-p]{32}$/.test(origin)
  );
}

/** Rejects DNS rebinding and ANY browser-originated request (including localhost web pages) on `/json/*`. */
export function bridgeHttpAllowed(
  headers: IncomingMessage['headers']
): boolean {
  if (!hostAllowed(headers.host)) return false;
  if (headers.origin !== undefined) return false;
  if (headers['sec-fetch-site'] !== undefined) return false;
  const mode =
    typeof headers['sec-fetch-mode'] === 'string'
      ? headers['sec-fetch-mode'].toLowerCase()
      : headers['sec-fetch-mode'] !== undefined
        ? String(headers['sec-fetch-mode']).toLowerCase()
        : '';
  // Node's built-in undici `fetch()` / `WebSocket` set `sec-fetch-mode: cors|websocket` + `user-agent: node`
  // with no Origin or Sec-Fetch-Site. Real browsers always send Sec-Fetch-Site (and Origin on WS/CORS).
  if (
    mode &&
    !(
      (mode === 'cors' || mode === 'websocket') &&
      headers['user-agent'] === 'node'
    )
  ) {
    return false;
  }
  return true;
}

/** Setup commands the runner sends before `goto`/`evaluate` that can safely no-op in JXA mode. */
export function isPassiveJxaSetupMethod(method: string): boolean {
  return (
    method.endsWith('.enable') ||
    method.endsWith('.disable') ||
    method === 'Page.setLifecycleEventsEnabled' ||
    method === 'Page.addScriptToEvaluateOnNewDocument' ||
    method === 'Target.setAutoAttach' ||
    method === 'Target.setDiscoverTargets' ||
    method.startsWith('Emulation.')
  );
}

/** Actionable error for active CDP domains unavailable in pure macOS Apple Events fallback. */
export function unsupportedJxaMethodError(method: string): string {
  return `${method} requires full CDP on defaultBrowser: enable chrome://inspect/#remote-debugging in Chrome (or load the Octocode Bridge extension), then re-run open.`;
}

/** Evaluates `expression` once inside an IIFE, resolving Promises and serializing `{ v }`. */
export function buildJxaEvaluateWrapper(expression: string): string {
  return `(() => { const __octoVal = (\n${expression}\n); return typeof __octoVal === 'object' && __octoVal !== null && typeof __octoVal.then === 'function' ? Promise.resolve(__octoVal).then(v => JSON.stringify({ v: v })) : JSON.stringify({ v: __octoVal }); })()`;
}

/** Minimal sanitized environment passed to `osascript` so process secrets never leak to JXA. */
export function buildSanitizedJxaEnv(
  reqJson: string,
  sourceEnv: NodeJS.ProcessEnv = process.env
): Record<string, string> {
  const clean: Record<string, string> = {
    PATH: sourceEnv.PATH ?? '/usr/bin:/bin:/usr/sbin:/sbin',
    HOME: sourceEnv.HOME ?? '',
    TMPDIR: sourceEnv.TMPDIR ?? '',
    USER: sourceEnv.USER ?? '',
    LANG: sourceEnv.LANG ?? 'en_US.UTF-8',
    OCTO_JXA_REQ: reqJson,
  };
  for (const [key, value] of Object.entries(sourceEnv)) {
    if (key.startsWith('OCTO_JXA_') && typeof value === 'string') {
      clean[key] = value;
    }
  }
  clean.OCTO_JXA_REQ = reqJson;
  return clean;
}

/** True only when `ps` confirms `pid` belongs to `default-browser-bridge` or an `octocode` daemon. */
export function isBridgeProcessCommand(
  command: string | null | undefined
): boolean {
  if (!command) return false;
  const lower = command.toLowerCase();
  return lower.includes('default-browser-bridge') || lower.includes('octocode');
}

function pidAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

function tokensMatch(provided: string, expected: string): boolean {
  if (!provided || !expected) return false;
  const a = Buffer.from(provided, 'utf8');
  const b = Buffer.from(expected, 'utf8');
  if (a.length !== b.length) return false;
  return timingSafeEqual(a, b);
}

function resolveDaemonBridgeToken(): string {
  const fromEnv = process.env.OCTO_BRIDGE_TOKEN?.trim() ?? '';
  return /^[0-9a-f]{32,}$/i.test(fromEnv)
    ? fromEnv
    : randomBytes(24).toString('hex');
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

/** True when a live `DevToolsActivePort` or remote bridge process is recorded on `port`. */
export function hasLiveDefaultBrowserBridge(
  port: string,
  stateDir: string
): boolean {
  const file = bridgeStateFile(stateDir, port);
  if (!existsSync(file)) return false;
  try {
    const record = JSON.parse(readFileSync(file, 'utf8')) as BridgeRecord;
    return Boolean(
      record?.pid &&
      Number.isSafeInteger(record.pid) &&
      record.pid > 1 &&
      record.pid !== process.pid &&
      pidAlive(record.pid) &&
      isBridgeProcessCommand(getProcessCommand(record.pid))
    );
  } catch {
    return false;
  }
}

/** Stops any local `DevToolsActivePort` bridge running on `port` without touching unrelated PIDs or Chrome. */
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
  if (
    !record?.pid ||
    !Number.isSafeInteger(record.pid) ||
    record.pid <= 1 ||
    record.pid === process.pid ||
    !pidAlive(record.pid)
  ) {
    return false;
  }
  if (!isBridgeProcessCommand(getProcessCommand(record.pid))) {
    return false;
  }
  try {
    process.kill(record.pid, 'SIGTERM');
  } catch {
    return false;
  }
  const deadline = Date.now() + 2500;
  while (Date.now() < deadline && pidAlive(record.pid)) {
    await new Promise(r => setTimeout(r, 60));
  }
  if (
    pidAlive(record.pid) &&
    isBridgeProcessCommand(getProcessCommand(record.pid))
  ) {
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
  remoteUrl,
}: {
  listenPort: string;
  upstreamWsUrl: string;
  family: string;
  stateDir: string;
  /** A remote browser (secret URL): handed to the daemon on stdin, stored only as a hash. */
  remoteUrl?: string;
}): Promise<{ wsUrl: string; browser: string; reused: boolean; pid: number }> {
  const identity = remoteUrl ? remoteIdentity(remoteUrl) : upstreamWsUrl;
  const file = bridgeStateFile(stateDir, listenPort);
  if (existsSync(file)) {
    try {
      const existing = JSON.parse(readFileSync(file, 'utf8')) as BridgeRecord;
      if (
        existing.pid &&
        pidAlive(existing.pid) &&
        isBridgeProcessCommand(getProcessCommand(existing.pid)) &&
        existing.upstreamWsUrl === identity &&
        typeof existing.token === 'string' &&
        existing.token.length >= 32
      ) {
        const expectedWsUrl = `ws://127.0.0.1:${listenPort}/devtools/browser/${existing.token}`;
        const v = await cdpHttp(listenPort, '/json/version');
        if (v?.webSocketDebuggerUrl === expectedWsUrl) {
          return {
            wsUrl: expectedWsUrl,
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
  const bridgeToken = randomBytes(24).toString('hex');
  const selfPath = fileURLToPath(import.meta.url);
  const child = spawn(
    process.execPath,
    [
      selfPath,
      '--daemon',
      '--listen-port',
      listenPort,
      ...(remoteUrl ? ['--remote'] : ['--upstream-ws', upstreamWsUrl]),
      '--family',
      family,
    ],
    {
      detached: true,
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...process.env, OCTO_BRIDGE_TOKEN: bridgeToken },
    }
  );

  // The secret URL rides stdin: argv is world-readable through ps.
  child.stdin.on('error', () => {});
  child.stdin.end(remoteUrl ?? '');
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
        error: remoteUrl
          ? `Timed out waiting 60s for the remote browser at ${redactRemoteUrl(remoteUrl)}`
          : 'Timed out waiting 60s for Chrome remote-debugging approval (click "Allow" in Chrome when prompted)',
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
        error: remoteUrl
          ? scrubRemote(
              err.trim() || `Bridge exited with code ${code ?? 'unknown'}`,
              remoteUrl
            )
          : err.trim() || `Bridge exited with code ${code ?? 'unknown'}`,
      });
    });
  });

  child.stdout.destroy();
  child.stderr.destroy();
  child.unref();

  if (!startup.ok || !child.pid) {
    if (
      child.pid &&
      pidAlive(child.pid) &&
      isBridgeProcessCommand(getProcessCommand(child.pid))
    ) {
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
    upstreamWsUrl: identity,
    family,
    ...(remoteUrl ? { remote: redactRemoteUrl(remoteUrl) } : {}),
    token: bridgeToken,
    startedAt: Date.now(),
  };
  writeFileSync(file, JSON.stringify(record), { mode: 0o600 });
  return {
    wsUrl: `ws://127.0.0.1:${listenPort}/devtools/browser/${bridgeToken}`,
    browser: startup.browser ?? 'Chrome',
    reused: false,
    pid: child.pid,
  };
}

// ---------------- Shared daemon infrastructure ----------------

type UpstreamPending = {
  resolve: (result: Record<string, unknown>) => void;
  reject: (error: Error) => void;
};

type ClientState = {
  peer?: Peer;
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

const BROWSER_CLOSE_ERROR =
  "Refusing Browser.close on the user's default Chrome; run cleanup to stop the local bridge instead.";
const REMOTE_CLOSE_ERROR =
  'Refusing Browser.close on a remote browser; run cleanup to stop the local bridge instead (the remote browser keeps running).';
const PERSONAL_CLOSE_ERROR =
  "Refusing to close a personal tab outside the 'Octocode🐙' group.";
const PERSONAL_ACTIVATE_ERROR =
  "Refusing to activate a personal tab outside the 'Octocode🐙' group.";
const PERSONAL_TAB_ACCESS_ERROR =
  "Refusing to access a personal tab outside the 'Octocode🐙' group.";
const BROWSER_COOKIE_DUMP_ERROR =
  "Refusing browser-wide cookie access on defaultBrowser; attach to an 'Octocode🐙' tab instead.";

const TARGET_SCOPED_BROWSER_METHODS = new Set([
  'Target.attachToTarget',
  'Target.activateTarget',
  'Target.closeTarget',
  'Target.getTargetInfo',
  'Target.exposeDevToolsProtocol',
  'Target.createDevToolsTarget',
]);

const BROWSER_COOKIE_METHODS = new Set([
  'Storage.getCookies',
  'Storage.setCookies',
  'Storage.clearCookies',
  'Network.getAllCookies',
]);

function isAllowedBridgeTarget(
  t: Record<string, unknown>,
  octoTabIds: ReadonlySet<string>
): boolean {
  const id = typeof t.targetId === 'string' ? t.targetId : '';
  if (id && octoTabIds.has(id)) return true;
  const url = typeof t.url === 'string' ? t.url : '';
  if (/^(?:chrome-extension|chrome|devtools|edge|brave):/i.test(url)) {
    return false;
  }
  const type = typeof t.type === 'string' ? t.type : '';
  if (
    type === 'page' ||
    type === 'browser' ||
    type === 'service_worker' ||
    type === 'background_page'
  ) {
    return false;
  }
  const parentId =
    typeof t.parentId === 'string' && t.parentId
      ? t.parentId
      : typeof t.openerId === 'string'
        ? t.openerId
        : '';
  return Boolean(parentId && octoTabIds.has(parentId));
}

function browserScopeRefusal(
  msg: CdpWireMessage,
  clientState: ClientState,
  octoTabIds: ReadonlySet<string>
): string | null {
  if (clientState.rootSessionId) return null;
  const method = typeof msg.method === 'string' ? msg.method : '';
  const sessionId =
    typeof msg.sessionId === 'string' ? msg.sessionId : undefined;
  if (sessionId && !clientState.childSessions.has(sessionId)) {
    return PERSONAL_TAB_ACCESS_ERROR;
  }
  if (BROWSER_COOKIE_METHODS.has(method) && !sessionId) {
    return BROWSER_COOKIE_DUMP_ERROR;
  }
  if (TARGET_SCOPED_BROWSER_METHODS.has(method)) {
    const targetId =
      typeof msg.params?.targetId === 'string' ? msg.params.targetId : '';
    if (!targetId || !octoTabIds.has(targetId)) {
      if (method === 'Target.closeTarget') return PERSONAL_CLOSE_ERROR;
      if (method === 'Target.activateTarget') return PERSONAL_ACTIVATE_ERROR;
      return PERSONAL_TAB_ACCESS_ERROR;
    }
  }
  if (method === 'Target.sendMessageToTarget') {
    const targetId =
      typeof msg.params?.targetId === 'string'
        ? msg.params.targetId
        : undefined;
    const innerSession =
      typeof msg.params?.sessionId === 'string'
        ? msg.params.sessionId
        : undefined;
    if (targetId !== undefined && !octoTabIds.has(targetId)) {
      return PERSONAL_TAB_ACCESS_ERROR;
    }
    if (
      innerSession !== undefined &&
      !clientState.childSessions.has(innerSession)
    ) {
      return PERSONAL_TAB_ACCESS_ERROR;
    }
    if (targetId === undefined && innerSession === undefined) {
      return PERSONAL_TAB_ACCESS_ERROR;
    }
  }
  return null;
}

function sendJson(res: ServerResponse, status: number, body: unknown) {
  const text = typeof body === 'string' ? body : JSON.stringify(body);
  res.writeHead(status, {
    'content-type':
      typeof body === 'string'
        ? 'text/plain; charset=utf-8'
        : 'application/json',
  });
  res.end(text);
}

function findCachedProtocolJson(): string | null {
  try {
    const dir = join(packageTmpDir(octocodeOutputBase()), 'protocol-cache');
    if (!existsSync(dir)) return null;
    const files = readdirSync(dir).filter(f => f.endsWith('.json'));
    if (!files.length) return null;
    return readFileSync(join(dir, files[0]), 'utf8');
  } catch {
    return null;
  }
}

function listenLoopback(server: Server, listenPort: number): Promise<void> {
  return new Promise<void>((resolveListen, rejectListen) => {
    server.once('error', rejectListen);
    server.listen(
      { port: listenPort, host: '127.0.0.1', exclusive: true },
      () => {
        server.off('error', rejectListen);
        resolveListen();
      }
    );
  });
}

export function createExtensionBridge(
  onCdpEvent?: (
    targetId: string,
    method: string,
    params: Record<string, unknown>
  ) => void
) {
  let extensionPeer: Peer | null = null;
  let extNextId = 1;
  const extPending = new Map<number, UpstreamPending>();

  return {
    connected: () => Boolean(extensionPeer && !extensionPeer.closed),
    call(
      method: string,
      params: Record<string, unknown> = {}
    ): Promise<Record<string, unknown>> {
      return new Promise((resCall, rejCall) => {
        if (!extensionPeer || extensionPeer.closed) {
          rejCall(new Error('No extension peer'));
          return;
        }
        const id = extNextId++;
        extPending.set(id, { resolve: resCall, reject: rejCall });
        extensionPeer.send(JSON.stringify({ id, method, params }));
      });
    },
    handleUpgrade(req: IncomingMessage, socket: Duplex, head: Buffer): boolean {
      const pathname = (req.url ?? '/').split('?')[0];
      if (pathname !== '/octocode-extension') return false;
      if (
        !hostAllowed(req.headers.host) ||
        !extensionOriginAllowed(req.headers.origin)
      ) {
        socket.destroy();
        return true;
      }
      if (extensionPeer && !extensionPeer.closed) {
        socket.write('HTTP/1.1 409 Conflict\r\nConnection: close\r\n\r\n');
        socket.destroy();
        return true;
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
            onCdpEvent &&
            msg.type === 'cdp-event' &&
            typeof msg.targetId === 'string' &&
            typeof msg.method === 'string'
          ) {
            onCdpEvent(msg.targetId, msg.method, msg.params ?? {});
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
      return true;
    },
    close() {
      extensionPeer?.close(1001);
      extensionPeer = null;
    },
  };
}

export function parseDevtoolsUpgrade(
  req: IncomingMessage,
  octoTabIds: ReadonlySet<string>,
  bridgeToken: string
): { ok: true; targetId?: string } | { ok: false } {
  if (!bridgeHttpAllowed(req.headers)) {
    return { ok: false };
  }
  const pathname = (req.url ?? '/').split('?')[0];
  const browserMatch = /^\/devtools\/browser\/([^/?#]+)$/.exec(pathname);
  if (browserMatch) {
    if (!tokensMatch(browserMatch[1], bridgeToken)) return { ok: false };
    return { ok: true };
  }
  const pageMatch = /^\/devtools\/page\/([^/?#]+)\/(.+)$/.exec(pathname);
  if (pageMatch) {
    if (!tokensMatch(pageMatch[1], bridgeToken)) return { ok: false };
    let targetId: string;
    try {
      targetId = decodeURIComponent(pageMatch[2]);
    } catch {
      return { ok: false };
    }
    if (!targetId || !octoTabIds.has(targetId)) return { ok: false };
    return { ok: true, targetId };
  }
  return { ok: false };
}

// ---------------- DevToolsActivePort daemon ----------------

/** A remote browser is dedicated to the agent: every target counts as the agent's own. */
class AllTargets extends Set<string> {
  override has(): boolean {
    return true;
  }
  override delete(): boolean {
    return true;
  }
}

async function runDaemon(
  listenPort: number,
  upstreamWsUrl: string,
  family = 'chrome',
  remoteUrl = ''
) {
  const bridgeToken = resolveDaemonBridgeToken();
  const remote = remoteUrl !== '';
  const shown = remote ? redactRemoteUrl(remoteUrl) : upstreamWsUrl;
  let socketUrl = upstreamWsUrl;
  let socketHeaders: Record<string, string> = {};
  if (remote) {
    const resolved = await resolveRemoteWebSocket(remoteUrl);
    socketUrl = resolved.url;
    socketHeaders = resolved.headers;
  }
  const upstream = remote
    ? new WebSocket(socketUrl, { headers: socketHeaders } as never)
    : new WebSocket(socketUrl);
  await new Promise<void>((resolveOpen, rejectOpen) => {
    const openTimer = setTimeout(() => {
      try {
        upstream.close();
      } catch {
        // Ignore close error on timed-out socket.
      }
      rejectOpen(
        new Error(
          `Timed out connecting to ${remote ? 'the remote browser' : 'default Chrome WebSocket'} at ${shown}`
        )
      );
    }, 10_000);
    upstream.addEventListener(
      'open',
      () => {
        clearTimeout(openTimer);
        resolveOpen();
      },
      { once: true }
    );
    upstream.addEventListener(
      'error',
      () => {
        clearTimeout(openTimer);
        rejectOpen(
          new Error(
            `Could not connect to ${remote ? 'the remote browser' : 'default Chrome'} at ${shown}`
          )
        );
      },
      { once: true }
    );
  });

  let nextId = 1;
  const internalPending = new Map<number, UpstreamPending>();
  const clientRoutes = new Map<number, ClientRoute>();
  const clients = new Set<ClientState>();
  // Strict personal-tab privacy: only tabs created inside Octocode🐙 (or popups opened by them) are exposed or closable.
  const octoTabIds = remote ? new AllTargets() : new Set<string>();
  const extBridge = remote
    ? { ...createExtensionBridge(), handleUpgrade: () => false }
    : createExtensionBridge();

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
          !msg.error &&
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
            ).filter(t => isAllowedBridgeTarget(t, octoTabIds)),
          };
        }
        if (!msg.error && typeof msg.result?.sessionId === 'string') {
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
        route.client.peer?.send(JSON.stringify(reply));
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
          octoTabIds.has(ti.openerId) &&
          !/^(?:chrome-extension|chrome|devtools):/i.test(
            typeof ti.url === 'string' ? ti.url : ''
          )
        ) {
          octoTabIds.add(ti.targetId);
        }
      }
      let wasOctoTabDestroyed = false;
      if (msg.method === 'Target.targetDestroyed') {
        const deadId = msg.params?.targetId;
        if (typeof deadId === 'string') {
          wasOctoTabDestroyed = octoTabIds.delete(deadId);
        }
      }
      if (msg.method === 'Target.detachedFromTarget') {
        const detachedSid = msg.params?.sessionId;
        if (typeof detachedSid === 'string') {
          for (const c of clients) c.childSessions.delete(detachedSid);
        }
      }
      const evSession =
        typeof msg.sessionId === 'string' ? msg.sessionId : undefined;
      for (const client of clients) {
        if (!client.rootSessionId) {
          if (evSession) {
            if (client.childSessions.has(evSession)) {
              client.peer?.send(JSON.stringify(msg));
            }
            continue;
          }
          if (
            msg.method === 'Target.targetCreated' ||
            msg.method === 'Target.targetInfoChanged'
          ) {
            const ti = msg.params?.targetInfo as
              Record<string, unknown> | undefined;
            if (!ti || !isAllowedBridgeTarget(ti, octoTabIds)) continue;
          } else if (
            msg.method === 'Target.targetDestroyed' &&
            !wasOctoTabDestroyed
          ) {
            continue;
          }
          client.peer?.send(JSON.stringify(msg));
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
          client.peer?.send(
            JSON.stringify({ method: msg.method, params: msg.params ?? {} })
          );
        } else if (evSession && client.childSessions.has(evSession)) {
          client.peer?.send(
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

  // Trigger Chrome's "Allow remote debugging?" consent prompt once and subscribe to child popup targets.
  const versionInfo = await sendUpstream('Browser.getVersion', {});
  await sendUpstream('Target.setDiscoverTargets', { discover: true }).catch(
    () => {}
  );

  const server = createServer((req, res) => {
    void (async () => {
      if (!bridgeHttpAllowed(req.headers)) {
        sendJson(res, 403, 'Forbidden');
        return;
      }
      const [pathname, search = ''] = (req.url ?? '/').split('?');
      try {
        if (pathname === '/json/version') {
          const v = await sendUpstream('Browser.getVersion', {});
          sendJson(res, 200, {
            Browser: v.product ?? versionInfo.product ?? 'Chrome',
            'Protocol-Version': v.protocolVersion ?? '1.3',
            'User-Agent': v.userAgent ?? '',
            'V8-Version': v.jsVersion ?? '',
            webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/browser/${bridgeToken}`,
          });
          return;
        }
        if (pathname === '/json' || pathname === '/json/list') {
          const { targetInfos = [] } = (await sendUpstream(
            'Target.getTargets',
            {}
          )) as { targetInfos?: Record<string, unknown>[] };
          const list = targetInfos
            .filter(t => isAllowedBridgeTarget(t, octoTabIds))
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
                webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${bridgeToken}/${id}`,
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
          const id =
            typeof created.targetId === 'string' ? created.targetId : '';
          if (id) octoTabIds.add(id);
          sendJson(res, 200, {
            id,
            targetId: id,
            type: 'page',
            title: '',
            url: targetUrl || 'about:blank',
            webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${bridgeToken}/${id}`,
          });
          return;
        }
        if (pathname.startsWith('/json/close/')) {
          const targetId = decodeURIComponent(
            pathname.slice('/json/close/'.length)
          );
          if (!octoTabIds.has(targetId)) {
            sendJson(res, 403, { error: PERSONAL_CLOSE_ERROR });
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
            sendJson(res, 403, { error: PERSONAL_ACTIVATE_ERROR });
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
    })();
  });

  server.on('upgrade', (req, socket, head) => {
    if (extBridge.handleUpgrade(req, socket, head)) return;
    const checked = parseDevtoolsUpgrade(req, octoTabIds, bridgeToken);
    if (!checked.ok) {
      socket.write('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n');
      socket.destroy();
      return;
    }
    const { targetId } = checked;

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
                  message: remote ? REMOTE_CLOSE_ERROR : BROWSER_CLOSE_ERROR,
                },
              })
            );
            return;
          }
          const scopeError = remote
            ? null
            : browserScopeRefusal(msg, clientState, octoTabIds);
          if (scopeError) {
            clientState.peer?.send(
              JSON.stringify({
                id: msg.id,
                error: { code: -32000, message: scopeError },
              })
            );
            return;
          }
          if (msg.method === 'Octocode.groupTabs' && remote) {
            clientState.peer?.send(
              JSON.stringify({ id: msg.id, result: { grouped: 0 } })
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
                if (extBridge.connected()) {
                  result = await extBridge.call(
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
                error: { code: -32000, message: PERSONAL_CLOSE_ERROR },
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
          } else {
            for (const sid of clientState.childSessions) {
              void sendUpstream('Target.detachFromTarget', {
                sessionId: sid,
              }).catch(() => {});
            }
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

  await listenLoopback(server, listenPort);

  const shutdown = () => {
    for (const client of clients) client.peer?.close(1001);
    clients.clear();
    extBridge.close();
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

// ---------------- macOS JXA / Extension fallback daemon ----------------

async function runJxa(
  appName: string,
  op: string,
  payload: Record<string, unknown> = {}
): Promise<Record<string, unknown>> {
  const wrappedExpr =
    op === 'eval' && typeof payload.expression === 'string'
      ? buildJxaEvaluateWrapper(payload.expression)
      : '';
  const reqPayload =
    op === 'eval' ? { ...payload, wrappedExpression: wrappedExpr } : payload;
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
      const wins = app.windows();
      for (let wi = 0; wi < wins.length; wi++) {
        const tabs = wins[wi].tabs();
        let matched = false;
        for (let ti = 0; ti < tabs.length; ti++) {
          if (anchorIds.has(safeStr(() => tabs[ti].id()))) {
            targetWin = wins[wi];
            matched = true;
            break;
          }
        }
        if (matched) break;
      }
      const tab = app.Tab({ url: targetUrl });
      targetWin.tabs.push(tab);
      if (!req.background) {
        try {
          targetWin.activeTabIndex = targetWin.tabs().length;
        } catch {}
      }
      out = { targetId: safeStr(() => tab.id()), groupTitle, groupedInStrip: false };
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
      for (let wi = 0; wi < wins.length; wi++) {
        const tabs = wins[wi].tabs();
        for (let ti = 0; ti < tabs.length; ti++) {
          if (wantedUrls.has(safeStr(() => tabs[ti].url()))) grouped++;
        }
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
        const raw = found.tab.execute({ javascript: req.wrappedExpression });
        const parsed = raw ? JSON.parse(String(raw)) : {};
        out = { ok: true, type: typeof parsed.v, value: parsed.v };
      } catch (err) {
        out = { ok: false, error: String(err && err.message ? err.message : err) };
      }
    }
    JSON.stringify(out);
  `;
  const reqJson = JSON.stringify({ appName, op, ...reqPayload });
  const { stdout } = await execFileAsync(
    'osascript',
    ['-l', 'JavaScript', '-e', script],
    {
      env: buildSanitizedJxaEnv(reqJson),
      timeout: 15000,
    }
  );
  return JSON.parse(stdout.trim() || '{}') as Record<string, unknown>;
}

async function runMacOsScriptingDaemon(listenPort: number, family: string) {
  const bridgeToken = resolveDaemonBridgeToken();
  const appName = macAppName(family);
  activateDefaultBrowserApp(family, 'darwin');
  const versionInfo = await runJxa(appName, 'version');

  const clients = new Set<ClientState>();
  // Strict personal-tab privacy: only tabs created inside Octocode🐙 are exposed, attachable, or closable.
  const octoTabIds = new Set<string>();

  const emitToTargetSessions = (
    targetId: string,
    method: string,
    params: Record<string, unknown>
  ) => {
    if (!octoTabIds.has(targetId)) return;
    const sessionName = `jxa-session-${targetId}`;
    for (const c of clients) {
      if (!c.rootSessionId) {
        if (c.childSessions.has(sessionName)) {
          c.peer?.send(
            JSON.stringify({ method, params, sessionId: sessionName })
          );
        }
      } else if (c.rootSessionId === sessionName) {
        c.peer?.send(JSON.stringify({ method, params }));
      }
    }
  };

  const extBridge = createExtensionBridge(emitToTargetSessions);

  const dispatchJxaCdp = async (
    method: string,
    params: Record<string, unknown> = {},
    targetId?: string
  ): Promise<Record<string, unknown>> => {
    if (method === 'Target.getTargets') {
      const raw = extBridge.connected()
        ? await extBridge.call('Target.getTargets', params)
        : await runJxa(appName, 'list');
      const targetInfos = Array.isArray(raw.targetInfos)
        ? (raw.targetInfos as Record<string, unknown>[]).filter(t =>
            isAllowedBridgeTarget(t, octoTabIds)
          )
        : [];
      return { ...raw, targetInfos };
    }
    if (method === 'Target.createTarget') {
      if (extBridge.connected()) {
        const created = await extBridge.call('Target.createTarget', params);
        if (typeof created.targetId === 'string' && created.targetId) {
          octoTabIds.add(created.targetId);
          await extBridge
            .call('Octocode.groupTabs', {
              targetIds: [created.targetId],
              title: 'Octocode🐙',
              color: 'purple',
            })
            .catch(() => {});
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
      if (!octoTabIds.has(id)) throw new Error(PERSONAL_CLOSE_ERROR);
      if (extBridge.connected()) {
        const res = await extBridge.call('Target.closeTarget', params);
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
      if (id && !octoTabIds.has(id)) throw new Error(PERSONAL_ACTIVATE_ERROR);
      if (extBridge.connected()) {
        return extBridge.call(
          method,
          id ? { ...params, targetId: id, octoTargetId: id } : params
        );
      }
      if (id) await runJxa(appName, 'activate', { targetId: id });
      return {};
    }
    if (method === 'Target.getTargetInfo') {
      const id =
        typeof params.targetId === 'string' ? params.targetId : targetId;
      if (!id || !octoTabIds.has(id))
        throw new Error(PERSONAL_TAB_ACCESS_ERROR);
      const info = await runJxa(appName, 'tabInfo', { targetId: id });
      return {
        targetInfo: {
          targetId: id,
          type: 'page',
          title: info.title ?? '',
          url: info.url ?? '',
          attached: true,
        },
      };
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
      if (extBridge.connected()) {
        return extBridge.call('Octocode.groupTabs', groupParams);
      }
      return runJxa(appName, 'group', groupParams);
    }
    if (method === 'Target.attachToTarget') {
      const id = typeof params.targetId === 'string' ? params.targetId : '';
      if (!octoTabIds.has(id)) {
        throw new Error(PERSONAL_TAB_ACCESS_ERROR);
      }
      return { sessionId: `jxa-session-${id}` };
    }
    if (targetId && !octoTabIds.has(targetId)) {
      throw new Error(PERSONAL_TAB_ACCESS_ERROR);
    }
    if (!targetId && BROWSER_COOKIE_METHODS.has(method)) {
      throw new Error(BROWSER_COOKIE_DUMP_ERROR);
    }
    if (extBridge.connected()) {
      return extBridge.call(
        method,
        targetId ? { ...params, octoTargetId: targetId } : params
      );
    }
    if (method === 'Browser.getVersion') return runJxa(appName, 'version');
    if (method === 'Target.detachFromTarget') return {};
    if (isPassiveJxaSetupMethod(method)) return {};
    if (!targetId) {
      if (method.startsWith('Extensions.')) {
        throw new Error('Extensions.loadUnpacked is not available');
      }
      throw new Error(unsupportedJxaMethodError(method));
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
          ? `${rawErr}. For DOM JS evaluation inside personal Chrome, check Chrome menu > View > Developer > Allow JavaScript from Apple Events, or load packages/octocode-browser-tools/extension at chrome://extensions.`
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
    throw new Error(unsupportedJxaMethodError(method));
  };

  const server = createServer((req, res) => {
    void (async () => {
      if (!bridgeHttpAllowed(req.headers)) {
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
            webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/browser/${bridgeToken}`,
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
                webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${bridgeToken}/${id}`,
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
            webSocketDebuggerUrl: `ws://127.0.0.1:${listenPort}/devtools/page/${bridgeToken}/${id}`,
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
        const message = errorMessage(e);
        const status = message.startsWith('Refusing ') ? 403 : 502;
        sendJson(res, status, { error: message });
      }
    })();
  });

  server.on('upgrade', (req, socket, head) => {
    if (extBridge.handleUpgrade(req, socket, head)) return;
    const checked = parseDevtoolsUpgrade(req, octoTabIds, bridgeToken);
    if (!checked.ok) {
      socket.write('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n');
      socket.destroy();
      return;
    }
    const rootSessionId = checked.targetId
      ? `jxa-session-${checked.targetId}`
      : undefined;
    const clientState: ClientState = {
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
              error: { code: -32000, message: BROWSER_CLOSE_ERROR },
            })
          );
          return;
        }
        const scopeError = browserScopeRefusal(msg, clientState, octoTabIds);
        if (scopeError) {
          clientState.peer?.send(
            JSON.stringify({
              id: msg.id,
              error: { code: -32000, message: scopeError },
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
            if (
              msg.method === 'Target.attachToTarget' &&
              typeof result.sessionId === 'string'
            ) {
              clientState.childSessions.add(result.sessionId);
            }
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

  await listenLoopback(server, listenPort);

  const shutdown = () => {
    for (const c of clients) c.peer?.close(1001);
    clients.clear();
    extBridge.close();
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

function isMainEntry(): boolean {
  const arg1 = process.argv[1];
  if (!arg1) return false;
  const selfPath = fileURLToPath(import.meta.url);
  try {
    return realpathSync(resolve(arg1)) === realpathSync(selfPath);
  } catch {
    return resolve(arg1) === selfPath;
  }
}

if (isMainEntry()) {
  const { getArg, hasFlag } = flagArgs(process.argv.slice(2));
  if (hasFlag('--daemon')) {
    const port = Number(getArg('--listen-port', '9222'));
    const ws = getArg('--upstream-ws', '');
    const family = getArg('--family', 'chrome');
    // A remote browser URL carries secrets: it arrives on stdin, never in argv.
    const remoteUrl = hasFlag('--remote') ? readFileSync(0, 'utf8').trim() : '';
    const runner = ws.startsWith('macos-jxa://')
      ? runMacOsScriptingDaemon(port, ws.slice('macos-jxa://'.length))
      : runDaemon(port, ws, family, remoteUrl);
    runner.catch(e => {
      process.stderr.write(`${errorMessage(e)}\n`);
      process.exit(1);
    });
  }
}
