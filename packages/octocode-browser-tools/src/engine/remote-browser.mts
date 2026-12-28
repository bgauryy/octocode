// Remote browser endpoints (`open {remote}`): a cloud provider's or any CDP WebSocket URL. These URLs
// usually carry an API key (query string or userinfo), so the secret form never reaches argv, disk,
// replies or logs: everything that is shown or stored uses `redactRemoteUrl` or `remoteIdentity`.
import { createHash } from 'node:crypto';

const REMOTE_SCHEMES = new Set(['ws:', 'wss:', 'http:', 'https:']);

/** Parses a remote endpoint; the message never echoes the input. */
export function parseRemoteUrl(raw: string): URL {
  let url: URL;
  try {
    url = new URL(raw.trim());
  } catch {
    throw new Error(
      'remote is not a valid URL: use ws://, wss://, http:// or https://'
    );
  }
  if (!REMOTE_SCHEMES.has(url.protocol))
    throw new Error(
      `remote needs a ws://, wss://, http:// or https:// URL, got ${url.protocol}//`
    );
  return url;
}

/** scheme://host/path with userinfo, query and fragment removed. */
export function redactRemoteUrl(raw: string): string {
  try {
    const url = parseRemoteUrl(raw);
    return `${url.protocol}//${url.host}${url.pathname === '/' ? '' : url.pathname}`;
  } catch {
    return '[remote]';
  }
}

/** What the bridge state file stores to match a later call: a hash, never the URL. */
export function remoteIdentity(raw: string): string {
  return `remote-sha256:${createHash('sha256').update(raw.trim()).digest('hex')}`;
}

/** Removes every secret part of `raw` (full URL, userinfo, query values) from `text`. */
export function scrubRemote(text: string, raw: string): string {
  if (!raw) return text;
  let out = text.split(raw.trim()).join(redactRemoteUrl(raw));
  try {
    const url = parseRemoteUrl(raw);
    const secrets = new Set<string>();
    for (const part of [url.username, url.password])
      if (part) secrets.add(part);
    for (const [, value] of url.searchParams) if (value) secrets.add(value);
    for (const secret of secrets)
      for (const form of new Set([secret, encodeURIComponent(secret)]))
        out = out.split(form).join('[redacted]');
  } catch {
    // An unparseable URL has no parts to scrub beyond the full text.
  }
  return out;
}

const DEFAULT_PORTS: Record<string, string> = {
  'ws:': '80',
  'http:': '80',
  'wss:': '443',
  'https:': '443',
};
const effectivePort = (url: URL) => url.port || DEFAULT_PORTS[url.protocol];

/** The browser WebSocket for `raw`: ws(s) as given, http(s) resolved through /json/version. */
export async function resolveRemoteWebSocket(raw: string): Promise<{
  url: string;
  headers: Record<string, string>;
}> {
  const given = parseRemoteUrl(raw);
  const headers: Record<string, string> = {};
  if (given.username || given.password)
    headers.authorization = `Basic ${Buffer.from(
      `${decodeURIComponent(given.username)}:${decodeURIComponent(given.password)}`
    ).toString('base64')}`;
  const bare = (url: URL) => {
    const copy = new URL(url.href);
    copy.username = '';
    copy.password = '';
    return copy;
  };
  if (given.protocol === 'ws:' || given.protocol === 'wss:')
    return { url: bare(given).href, headers };
  const version = bare(given);
  version.pathname = `${version.pathname.replace(/\/$/, '')}/json/version`;
  let body: { webSocketDebuggerUrl?: unknown };
  try {
    const res = await fetch(version, {
      headers,
      redirect: 'error',
      signal: AbortSignal.timeout(10_000),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    body = (await res.json()) as typeof body;
  } catch (e) {
    // eslint-disable-next-line preserve-caught-error -- the cause can carry the secret URL; its message is scrubbed instead
    throw new Error(
      `Could not read /json/version from ${redactRemoteUrl(raw)}: ${scrubRemote(e instanceof Error ? e.message : String(e), raw)}`
    );
  }
  if (typeof body.webSocketDebuggerUrl !== 'string')
    throw new Error(
      `${redactRemoteUrl(raw)}/json/version has no webSocketDebuggerUrl`
    );
  let ws: URL;
  try {
    ws = new URL(body.webSocketDebuggerUrl);
  } catch {
    throw new Error(
      `${redactRemoteUrl(raw)}/json/version returned an invalid webSocketDebuggerUrl`
    );
  }
  // The credentials (query, Authorization) go only to the host the user named.
  if (
    ws.hostname.toLowerCase() !== given.hostname.toLowerCase() ||
    effectivePort(ws) !== effectivePort(given)
  )
    throw new Error(
      `${redactRemoteUrl(raw)}/json/version names another host (${ws.hostname}:${effectivePort(ws)}) for its WebSocket; credentials are not sent there. Pass the ws:// or wss:// URL directly.`
    );
  // Providers that put the key in the query expect it on the WebSocket too.
  if (!ws.search && given.search) ws.search = given.search;
  ws.username = '';
  ws.password = '';
  return { url: ws.href, headers };
}
