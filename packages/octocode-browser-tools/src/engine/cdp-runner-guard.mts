// Scripts use CDP over local Chrome only. The guard refuses non-loopback
// fetch, WebSocket, net.Socket.connect (so node:http, node:https, node:tls and
// ws clients too), Unix domain sockets, dns lookups/resolves (including Resolver
// instances) and dgram send/connect. The runner pins loopback to its browser's
// port, and checks that the browser there is the launch the consent check approved.
// NOT a complete boundary: child_process, worker threads that load their own
// copies, native addons, and in-process opt-outs are not covered.
// No exemptions: source maps load through CDP Network.loadNetworkResource.

import dgram from 'node:dgram';
import dns from 'node:dns';
import http from 'node:http';
import https from 'node:https';
import { syncBuiltinESMExports } from 'node:module';
import net from 'node:net';

function isValidIpv4(ip: string): boolean {
  const parts = ip.split('.');
  if (parts.length !== 4) return false;
  return parts.every(
    part =>
      /^\d{1,3}$/.test(part) &&
      (part === '0' || !part.startsWith('0')) &&
      Number(part) >= 0 &&
      Number(part) <= 255
  );
}

/**
 * Canonicalizes host literals, including IPv6 brackets, IPv6-mapped IPv4
 * (`::ffff:127.0.0.1`, `::ffff:7f00:1`, `[::ffff:7f00:1]`), and unspecified
 * wildcard addresses (`0.0.0.0`, `::`, `[::]`).
 */
export function normalizeEndpointHost(host: unknown): string | null {
  if (typeof host !== 'string') return null;
  const raw = host.trim();
  if (!raw) return null;
  const h = raw.replace(/^\[|\]$/g, '').toLowerCase();
  if (h === 'localhost') return 'localhost';
  if (h === '::1' || /^(?:0+:){7}0*1$/.test(h)) return '::1';
  if (h === '::' || h === '0.0.0.0' || /^(?:0+:){7}0+$/.test(h)) {
    return '0.0.0.0';
  }
  if (isValidIpv4(h)) return h;

  const mappedDotted =
    /^(?:::|(?:0+:){1,5})ffff:(\d{1,3}(?:\.\d{1,3}){3})$/.exec(h);
  if (mappedDotted && isValidIpv4(mappedDotted[1])) {
    return mappedDotted[1];
  }

  const mappedHex =
    /^(?:::|(?:0+:){1,5})ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(h);
  if (mappedHex) {
    const hi = Number.parseInt(mappedHex[1], 16);
    const lo = Number.parseInt(mappedHex[2], 16);
    return `${(hi >> 8) & 0xff}.${hi & 0xff}.${(lo >> 8) & 0xff}.${lo & 0xff}`;
  }

  return h;
}

/** True for a loopback hostname or address; a name is judged as written, never resolved. */
export function isLoopbackHost(host: unknown): boolean {
  const normalized = normalizeEndpointHost(host);
  if (!normalized) return false;
  if (normalized === 'localhost' || normalized === '::1') return true;
  return isValidIpv4(normalized) && normalized.startsWith('127.');
}

/**
 * The browser a DevTools browser WebSocket URL names: its path (`/devtools/browser/<id>`). Chrome
 * echoes the request's Host into the URL and draws a new id at every launch, so the path alone
 * names one browser launch.
 */
export function browserEndpoint(wsUrl: unknown): string | undefined {
  if (typeof wsUrl !== 'string') return undefined;
  try {
    const { pathname } = new URL(wsUrl);
    return pathname.startsWith('/devtools/browser/') ? pathname : undefined;
  } catch {
    return undefined;
  }
}

/** Runner flag carrying the browser launch the caller's consent check approved (attach-consent). */
export const BROWSER_ENDPOINT_FLAG = '--browser-endpoint';
/** Its value when no browser answered at the check: a browser that answers later was never checked. */
export const NO_BROWSER = '-';

/**
 * Refusal when the browser answering now (`wsUrl`, its /json/version webSocketDebuggerUrl) is not
 * the launch the consent check approved: a restart or another process took the port in between.
 * Undefined when they match or when no check ran (`approved` unset).
 */
export function browserSwapRefusal(
  port: string,
  approved: string | undefined,
  wsUrl: unknown
): string | undefined {
  if (!approved) return undefined;
  const expected = approved === NO_BROWSER ? undefined : approved;
  if (browserEndpoint(wsUrl) === expected) return undefined;
  return `The browser on port ${port} is not the one the consent check approved: another browser launch took the port after the check. Nothing was run on it; call again so the browser now on port ${port} is checked.`;
}

// ---------- a page on another browser's DevTools endpoint ----------

// Captured before restrictNetworkToLocalhost wraps fetch: only isDevtoolsEndpoint uses it, for one
// fixed read that names no caller-chosen path and returns only a verdict.
const unguardedFetch = globalThis.fetch;

/** Bound of one DevTools probe: the same as the package's own /json/version liveness check. */
export const DEVTOOLS_PROBE_MS = 2000;

/** The address a DevTools probe for `hostname` uses, or undefined when the host is not this machine. */
export function loopbackProbeHost(hostname: string): string | undefined {
  const host = normalizeEndpointHost(hostname);
  if (!host) return undefined;
  // Chrome resolves localhost and *.localhost to loopback itself, and 0.0.0.0 reaches this machine.
  if (host === 'localhost' || host.endsWith('.localhost') || host === '0.0.0.0')
    return '127.0.0.1';
  if (host === '::1') return '[::1]';
  return isLoopbackHost(host) ? host : undefined;
}

/**
 * True when a browser's DevTools endpoint answers /json/version at `host`:`port` (a
 * `/devtools/browser/<id>` socket URL). A dev server, a refused port or no answer within
 * `timeoutMs` is false. The read passes the port pin: it is this fixed GET and yields only the verdict.
 */
export async function isDevtoolsEndpoint(
  host: string,
  port: string,
  timeoutMs = DEVTOOLS_PROBE_MS
): Promise<boolean> {
  try {
    const reply = await unguardedFetch(`http://${host}:${port}/json/version`, {
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!reply.ok) return false;
    const version = (await reply.json()) as { webSocketDebuggerUrl?: unknown };
    return browserEndpoint(version?.webSocketDebuggerUrl) !== undefined;
  } catch {
    return false;
  }
}

/**
 * Refusal when `url` (the page or frame a step runs JS in) is served by another browser's DevTools
 * endpoint: a loopback host on a port other than `ownPort` that answers /json/version as a browser.
 * JS of that origin can open that browser's page sockets, and a URL built at run time escapes the
 * call-text check, so the document itself is checked. `verdicts` caches each host:port for one run;
 * a loopback dev server is probed once and stays reachable.
 */
export async function devtoolsPageRefusal(
  url: unknown,
  ownPort: string,
  verdicts: Map<string, Promise<boolean>> = new Map(),
  timeoutMs = DEVTOOLS_PROBE_MS
): Promise<string | undefined> {
  if (typeof url !== 'string' || !url) return undefined;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return undefined;
  }
  if (!/^https?:$/.test(parsed.protocol)) return undefined;
  const host = loopbackProbeHost(parsed.hostname);
  const port = parsed.port || (parsed.protocol === 'https:' ? '443' : '80');
  if (!host || port === ownPort) return undefined;
  const key = `${host}:${port}`;
  let verdict = verdicts.get(key);
  if (!verdict) {
    verdict = isDevtoolsEndpoint(host, port, timeoutMs);
    verdicts.set(key, verdict);
  }
  if (!(await verdict)) return undefined;
  return `DEVTOOLS_ENDPOINT_PAGE The page is at ${parsed.origin}${parsed.pathname}, the DevTools endpoint of the browser on port ${port}: JS there can drive that browser, so nothing ran in it. Navigate the tab away first (run with a goto step), or act on that browser with connection.port ${port} after open with attach and acknowledge.`;
}

function refuse(what: string, target: unknown): never {
  throw new Error(
    `[SANDBOX] ${what} blocked: only loopback allowed (attempted: ${String(target)})`
  );
}

function refusePort(what: string, target: unknown, allowedPort: number): never {
  throw new Error(
    `[SANDBOX] ${what} blocked: only loopback port ${allowedPort} allowed (attempted: ${String(target)})`
  );
}

let activeAllowedPort: number | undefined;
/** The RPC port of the pinned browser's own pipe host (an isolated Chrome open launched), if any. */
let activeHostPort: number | undefined;
let networkInstalled = false;

/** The options a pin takes: the browser's DevTools port and its own pipe host RPC port. */
type PinOptions = {
  allowedPort?: number | string;
  pipeHostPort?: number | string;
};

/** A port given as a number or its decimal text, in 1..65535; anything else throws. */
function pinPort(value: number | string, what: string): number {
  const port =
    typeof value === 'string' && /^\d+$/.test(value.trim())
      ? Number(value.trim())
      : value;
  if (
    typeof port !== 'number' ||
    !Number.isSafeInteger(port) ||
    port < 1 ||
    port > 65535
  )
    throw new Error(
      `[SANDBOX] ${what} needs a port 1-65535 (got: ${textOf(value)})`
    );
  return port;
}

/** True when the pin lets `port` through: the browser's port or its pipe host's. */
const pinnedPort = (port: number, allowedPort: number) =>
  port === allowedPort ||
  (allowedPort === activeAllowedPort && port === activeHostPort);

/**
 * The port a pin names: a number or its decimal text (a CLI or env value) in 1..65535. An explicit
 * value that names no port throws: silently leaving the network unpinned would widen it.
 */
function resolveAllowedPortOption(
  option?: number | string | PinOptions
): number | undefined {
  const explicit =
    typeof option === 'object' && option !== null ? option.allowedPort : option;
  if (explicit !== undefined) return pinPort(explicit, 'network pin');
  const fromEnv = process.env.OCTO_ALLOWED_CDP_PORT?.trim();
  if (fromEnv && /^\d+$/.test(fromEnv)) {
    const parsed = Number(fromEnv);
    if (parsed >= 1 && parsed <= 65535) return parsed;
  }
  return undefined;
}

function textOf(value: unknown): string {
  if (value === undefined || value === null) return '';
  if (typeof value === 'string') return value;
  if (
    typeof value === 'number' ||
    typeof value === 'boolean' ||
    typeof value === 'bigint'
  ) {
    return String(value);
  }
  if (typeof value === 'symbol') return value.toString();
  try {
    return JSON.stringify(value) ?? '';
  } catch {
    return Object.prototype.toString.call(value);
  }
}

export function checkEndpoint(
  what: string,
  host: unknown,
  port?: unknown,
  allowedPort = activeAllowedPort
) {
  const normalized = normalizeEndpointHost(host);
  if (
    allowedPort !== undefined &&
    (normalized === '0.0.0.0' || isLoopbackHost(host))
  ) {
    const numericPort = Number(port);
    if (normalized === '0.0.0.0') {
      if (!Number.isSafeInteger(numericPort) || numericPort !== allowedPort) {
        refusePort(what, `${String(host)}:${textOf(port)}`, allowedPort);
      }
      refuse(what, host);
    }
    if (
      !Number.isSafeInteger(numericPort) ||
      !pinnedPort(numericPort, allowedPort)
    ) {
      refusePort(what, `${String(host)}:${textOf(port)}`, allowedPort);
    }
    return;
  }
  if (!isLoopbackHost(host)) refuse(what, host);
}

/** Extracts `{ host, port }` for `net.Socket.connect`; unconditionally blocks Unix domain sockets and custom lookups. */
function parseConnectEndpoint(args: unknown[]): {
  host: string;
  port: number | undefined;
} {
  let [first, second] = args;
  // net.connect, net.createConnection and node:http call socket.connect([options, callback]).
  if (Array.isArray(first)) [first, second] = first;
  if (first && typeof first === 'object') {
    const o = first as {
      path?: unknown;
      host?: unknown;
      port?: unknown;
      lookup?: unknown;
    };
    if (typeof o.path === 'string' && o.path.length > 0) {
      refuse('net', `unix:${o.path}`);
    }
    if (o.path !== undefined && o.path !== null) {
      refuse('net', `unix:${textOf(o.path)}`);
    }
    // A custom lookup picks the address after this check, so the name alone proves nothing.
    if (o.lookup) refuse('net', 'custom lookup');
    const host =
      o.host === undefined || o.host === null || o.host === ''
        ? 'localhost'
        : textOf(o.host);
    const port = o.port !== undefined ? Number(o.port) : undefined;
    return { host, port };
  }
  if (typeof first === 'string' && Number.isNaN(Number(first))) {
    refuse('net', `unix:${first}`);
  }
  const port =
    typeof first === 'number' || typeof first === 'string'
      ? Number(first)
      : undefined;
  const host =
    typeof second === 'string' && second.length > 0 ? second : 'localhost';
  return { host, port };
}

function checkUrlEndpoint(what: 'fetch' | 'WebSocket', rawUrl: unknown) {
  let parsed: URL;
  try {
    parsed = new URL(String(rawUrl));
  } catch {
    throw new Error(
      `[SANDBOX] ${what} blocked: only localhost allowed (attempted: ${String(rawUrl)})`
    );
  }
  if (!['http:', 'https:', 'ws:', 'wss:'].includes(parsed.protocol)) {
    throw new Error(
      `[SANDBOX] ${what} blocked: only localhost allowed (attempted: ${String(rawUrl)})`
    );
  }
  const defaultPort =
    parsed.protocol === 'https:' || parsed.protocol === 'wss:' ? 443 : 80;
  const port = parsed.port ? Number(parsed.port) : defaultPort;
  if (!isLoopbackHost(parsed.hostname)) {
    throw new Error(
      `[SANDBOX] ${what} blocked: only localhost allowed (attempted: ${String(rawUrl)})`
    );
  }
  if (activeAllowedPort !== undefined && !pinnedPort(port, activeAllowedPort)) {
    refusePort(what, String(rawUrl), activeAllowedPort);
  }
}

/**
 * Refuses non-loopback fetch, WebSocket, TCP, Unix sockets, DNS and UDP use; optionally pins
 * `allowedPort` (a number or its decimal text), plus `pipeHostPort`, the RPC port of that browser's
 * own pipe host, which serves its persistent CDP state.
 */
export function restrictNetworkToLocalhost(
  options?: number | string | PinOptions
) {
  const resolvedPort = resolveAllowedPortOption(options);
  const hostOption =
    typeof options === 'object' && options !== null
      ? options.pipeHostPort
      : undefined;
  const hostPort =
    hostOption === undefined ? undefined : pinPort(hostOption, 'pipe host pin');
  // The first pin holds: code that runs after it cannot move the network to another port.
  if (
    resolvedPort !== undefined &&
    activeAllowedPort !== undefined &&
    resolvedPort !== activeAllowedPort
  )
    refusePort('network pin change', resolvedPort, activeAllowedPort);
  // The pipe host joins only the first pin, beside the browser port it belongs to.
  if (hostPort !== undefined && hostPort !== activeHostPort) {
    if (activeAllowedPort !== undefined || resolvedPort === undefined)
      throw new Error(
        `[SANDBOX] network pin change blocked: pipeHostPort joins only the first allowedPort pin (attempted: ${hostPort})`
      );
    activeHostPort = hostPort;
  }
  if (resolvedPort !== undefined) {
    activeAllowedPort = resolvedPort;
  }
  if (networkInstalled) return;
  networkInstalled = true;

  restrictNodeNetwork();
  const origFetch = globalThis.fetch;
  const OrigWS = globalThis.WebSocket;
  globalThis.fetch = function restrictedFetch(input, init) {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.href
          : (input?.url ?? '');
    checkUrlEndpoint('fetch', url);
    return origFetch(input, init);
  };
  globalThis.WebSocket = class RestrictedWebSocket extends OrigWS {
    constructor(url: string | URL, ...args: [protocols?: string | string[]]) {
      checkUrlEndpoint('WebSocket', url);
      super(url, ...args);
    }
  };
}

function guardHttpSocketPath(args: unknown[]) {
  for (const arg of args) {
    if (
      arg &&
      typeof arg === 'object' &&
      !(arg instanceof URL) &&
      'socketPath' in arg &&
      (arg as { socketPath?: unknown }).socketPath
    ) {
      refuse(
        'http',
        `unix:${String((arg as { socketPath?: unknown }).socketPath)}`
      );
    }
  }
}

function restrictNodeNetwork() {
  const origConnect = net.Socket.prototype.connect as (
    ...a: unknown[]
  ) => unknown;
  net.Socket.prototype.connect = function restrictedConnect(
    this: net.Socket,
    ...args: unknown[]
  ) {
    const { host, port } = parseConnectEndpoint(args);
    checkEndpoint('net', host, port);
    return origConnect.apply(this, args);
  } as typeof net.Socket.prototype.connect;

  for (const mod of [http, https] as unknown as Record<
    string,
    (...a: unknown[]) => unknown
  >[]) {
    for (const fnName of ['request', 'get']) {
      const orig = mod[fnName];
      if (typeof orig !== 'function') continue;
      mod[fnName] = function restrictedHttp(this: unknown, ...args: unknown[]) {
        guardHttpSocketPath(args);
        return orig.apply(this, args);
      };
    }
  }

  const dnsTarget = dns as unknown as Record<string, unknown>;
  const promisesTarget = dns.promises as unknown as Record<string, unknown>;
  const resolverProto = dns.Resolver.prototype as unknown as Record<
    string,
    unknown
  >;
  const promisesResolverProto = dns.promises.Resolver
    .prototype as unknown as Record<string, unknown>;

  const wrapDns = (
    target: Record<string, unknown>,
    name: string,
    asAsync: boolean
  ) => {
    const orig = target[name] as (...a: unknown[]) => unknown;
    target[name] = function restrictedDns(this: unknown, ...args: unknown[]) {
      try {
        if (name === 'setServers') {
          refuse('dns', 'setServers');
        }
        // lookupService takes an address, the rest a hostname: both first.
        checkEndpoint('dns', args[0]);
      } catch (err) {
        if (asAsync) return Promise.reject(err);
        throw err;
      }
      return orig.apply(this, args);
    };
  };

  for (const [target, asAsync] of [
    [dnsTarget, false],
    [promisesTarget, true],
    [resolverProto, false],
    [promisesResolverProto, true],
  ] as const) {
    for (const name of Object.getOwnPropertyNames(target)) {
      if (
        typeof target[name] === 'function' &&
        /^(lookup|lookupService|resolve\w*|reverse|setServers)$/.test(name)
      ) {
        wrapDns(target, name, asAsync);
      }
    }
  }

  const sockProto = dgram.Socket.prototype as unknown as Record<
    string,
    (...a: unknown[]) => unknown
  >;
  for (const name of ['send', 'connect']) {
    const orig = sockProto[name];
    sockProto[name] = function restrictedDgram(
      this: unknown,
      ...args: unknown[]
    ) {
      if (name === 'connect') {
        const [port, address] = args;
        checkEndpoint('dgram', address ?? 'localhost', port);
      } else {
        // send(msg, [offset, length,] port, address)
        const rest = args.slice(1);
        const strHost = rest.find((a): a is string => typeof a === 'string');
        const nums = rest.filter((a): a is number => typeof a === 'number');
        const port = nums.at(-1);
        checkEndpoint('dgram', strHost ?? 'localhost', port);
      }
      return orig.apply(this, args);
    };
  }
  syncBuiltinESMExports();
}
