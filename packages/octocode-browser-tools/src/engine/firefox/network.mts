// Network evidence on Firefox: a HAR 1.2 file from observed events, findings for failures, and HAR replay
// through BiDi network intercepts (provideResponse / continueRequest / failRequest).
import { existsSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { isAbsolute, join, resolve } from 'node:path';
import type { BidiClient, BidiEvent } from './bidi.mjs';
import type { EventLog, NetRecord } from './events.mjs';

const isoOf = (ms: number) => new Date(ms).toISOString();

function queryString(url: string) {
  try {
    return [...new URL(url).searchParams].map(([name, value]) => ({
      name,
      value,
    }));
  } catch {
    return [];
  }
}

function harEntry(row: NetRecord) {
  const time = Math.max(0, (row.endedMs ?? row.startedMs) - row.startedMs);
  const status = row.status ?? 0;
  return {
    startedDateTime: isoOf(row.startedMs),
    time,
    request: {
      method: row.method,
      url: row.url,
      httpVersion: row.protocol || 'HTTP/1.1',
      cookies: [],
      headers: row.requestHeaders,
      queryString: queryString(row.url),
      headersSize: -1,
      bodySize: 0,
    },
    response: {
      status,
      statusText: row.statusText ?? row.error ?? '',
      httpVersion: row.protocol || 'HTTP/1.1',
      cookies: [],
      headers: row.responseHeaders,
      content: {
        size: Math.max(0, row.bodySize ?? 0),
        mimeType: row.mimeType ?? '',
      },
      redirectURL:
        row.responseHeaders.find(h => h.name.toLowerCase() === 'location')
          ?.value ?? '',
      headersSize: row.headersSize ?? -1,
      bodySize: row.bodySize ?? -1,
      ...(row.error ? { _error: row.error } : {}),
    },
    cache: {},
    timings: { send: 0, wait: time, receive: 0 },
    ...(row.fromCache ? { _fromCache: true } : {}),
  };
}

/** A HAR 1.2 document of the requests in `records`. */
export function buildHar(records: NetRecord[], version = '') {
  return {
    log: {
      version: '1.2',
      creator: { name: 'octocode-browser-tools', version: version || '1' },
      browser: { name: 'Firefox', version },
      pages: [],
      entries: records.map(harEntry),
    },
  };
}

export type ObserveSummary = {
  requests: number;
  failed: number;
  httpErrors: number;
  consoleErrors: number;
  exceptions: number;
  har: string;
};

const clip = (text: string, n = 300) =>
  text.length > n ? `${text.slice(0, n - 1)}…` : text;

/** Findings (one line each) for 4xx/5xx responses, failed requests, console errors and uncaught exceptions. */
export function findingsOf(events: EventLog): {
  lines: string[];
  httpErrors: number;
  failed: number;
  consoleErrors: number;
  exceptions: number;
} {
  const lines: string[] = [];
  let httpErrors = 0;
  let failed = 0;
  for (const row of events.network()) {
    if (row.error) {
      failed++;
      lines.push(
        `[FINDING] NETWORK_FAILED ${row.method} ${row.url} ${clip(row.error)}`
      );
    } else if ((row.status ?? 0) >= 400) {
      httpErrors++;
      lines.push(`[FINDING] HTTP_ERROR ${row.status} ${row.method} ${row.url}`);
    }
  }
  let consoleErrors = 0;
  let exceptions = 0;
  for (const entry of events.logs) {
    const where = entry.url
      ? ` (${entry.url}${entry.line === undefined ? '' : `:${entry.line}`})`
      : '';
    if (entry.type === 'javascript' && entry.level === 'error') {
      exceptions++;
      lines.push(`[FINDING] UNCAUGHT_EXCEPTION ${clip(entry.text)}${where}`);
    } else if (entry.level === 'error') {
      consoleErrors++;
      lines.push(`[FINDING] CONSOLE_ERROR ${clip(entry.text)}${where}`);
    }
  }
  return { lines, httpErrors, failed, consoleErrors, exceptions };
}

/** Writes network.har and console/exception findings of a finished observation; returns the summary. */
export function writeObservation(
  events: EventLog,
  outputDir: string,
  log: (line: string) => void,
  version?: string
): ObserveSummary {
  const records = events.network();
  const file = join(outputDir, 'network.har');
  writeFileSync(
    file,
    `${JSON.stringify(buildHar(records, version), null, 2)}\n`,
    {
      mode: 0o600,
      flag: 'wx',
    }
  );
  log(`[ARTIFACT] NETWORK_HAR ${file}`);
  const found = findingsOf(events);
  for (const line of found.lines) log(line);
  log(
    `[METRIC] NETWORK requests=${records.length} failed=${found.failed} httpErrors=${found.httpErrors} consoleErrors=${found.consoleErrors} exceptions=${found.exceptions}`
  );
  return {
    requests: records.length,
    failed: found.failed,
    httpErrors: found.httpErrors,
    consoleErrors: found.consoleErrors,
    exceptions: found.exceptions,
    har: file,
  };
}

export type HarRouteSpec = {
  file: string;
  urlPattern?: string;
  notFound?: 'abort' | 'continue';
  acknowledge?: boolean;
};
export type HarRouteSummary = {
  file: string;
  totalEntries: number;
  fulfilled: number;
  continued: number;
  aborted: number;
  notFound: 'abort' | 'continue';
};

type HarHeader = { name?: string; value?: unknown };
type HarRecorded = {
  request?: { url?: string; method?: string };
  response?: {
    status?: number;
    statusText?: string;
    redirectURL?: string;
    headers?: HarHeader[];
    content?: { text?: string; encoding?: string; mimeType?: string };
  };
};

const SKIPPED_HEADERS = new Set([
  'content-encoding',
  'content-length',
  'transfer-encoding',
  'connection',
  'keep-alive',
  'set-cookie',
]);

const harKey = (method: string, url: string) => {
  try {
    const parsed = new URL(url);
    parsed.hash = '';
    return `${method.toUpperCase()} ${parsed.href}`;
  } catch {
    return `${method.toUpperCase()} ${url}`;
  }
};

const within = (path: string, root: string) =>
  path === root || path.startsWith(root.endsWith('/') ? root : `${root}/`);

/** The HAR file path, refused unless it stays inside the workspace or the .octocode output directory. */
export function resolveHarFile(
  file: string,
  workspace: string,
  outputBase: string
): string {
  const path = isAbsolute(file) ? file : resolve(workspace, file);
  if (!existsSync(path))
    throw new Error(`routeFromHar.file not found: ${file}`);
  const real = realpathSync(path);
  const roots = [workspace, outputBase].map(root => {
    try {
      return realpathSync(root);
    } catch {
      return root;
    }
  });
  if (!roots.some(root => within(real, root)))
    throw new Error(
      `routeFromHar.file must stay inside the workspace or .octocode output directory: ${file}`
    );
  return real;
}

const headerOut = (name: string, value: string) => ({
  name,
  value: { type: 'string', value },
});

function bodyOf(entry: HarRecorded) {
  const content = entry.response?.content;
  if (typeof content?.text !== 'string') return undefined;
  const value =
    content.encoding?.toLowerCase() === 'base64'
      ? content.text
      : Buffer.from(content.text, 'utf8').toString('base64');
  return { type: 'base64', value };
}

function responseHeaders(entry: HarRecorded) {
  const out: ReturnType<typeof headerOut>[] = [];
  let hasType = false;
  for (const header of entry.response?.headers ?? []) {
    const name = (header.name ?? '').trim();
    const lower = name.toLowerCase();
    if (!name || lower.startsWith(':') || SKIPPED_HEADERS.has(lower)) continue;
    if (lower === 'content-type') hasType = true;
    out.push(
      headerOut(name, typeof header.value === 'string' ? header.value : '')
    );
  }
  const mime = entry.response?.content?.mimeType;
  if (!hasType && mime) out.push(headerOut('content-type', mime));
  return out;
}

/** A running replay: stop() removes the intercept and returns what was answered. */
export type HarRoute = { stop: () => Promise<HarRouteSummary> };

/**
 * Intercepts the tab's requests and answers them from a HAR file, in recorded order per method + URL.
 * Requests missing from the HAR fail (default) or continue to the network.
 */
export async function startHarRoute(
  client: BidiClient,
  context: string,
  spec: HarRouteSpec,
  harFile: string
): Promise<HarRoute> {
  const parsed = JSON.parse(readFileSync(harFile, 'utf8')) as {
    log?: { entries?: HarRecorded[] };
  };
  const buckets = new Map<string, { entries: HarRecorded[]; cursor: number }>();
  let total = 0;
  for (const entry of parsed.log?.entries ?? []) {
    const url = entry.request?.url;
    const status = entry.response?.status;
    if (typeof url !== 'string' || typeof status !== 'number') continue;
    if (status < 100 || status > 599) continue;
    if (status >= 300 && status < 400 && entry.response?.redirectURL) continue;
    const key = harKey(entry.request?.method ?? 'GET', url);
    const bucket = buckets.get(key) ?? { entries: [], cursor: 0 };
    bucket.entries.push(entry);
    buckets.set(key, bucket);
    total++;
  }
  const notFound = spec.notFound ?? 'abort';
  const summary: HarRouteSummary = {
    file: harFile,
    totalEntries: total,
    fulfilled: 0,
    continued: 0,
    aborted: 0,
    notFound,
  };
  // BiDi string patterns are literal URLs: a glob intercepts every request and is matched here.
  const glob =
    spec.urlPattern && spec.urlPattern !== '*' ? spec.urlPattern : undefined;
  const literal = glob !== undefined && !glob.includes('*');
  const matches = glob
    ? new RegExp(
        `^${glob
          .split('*')
          .map(part => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&'))
          .join('.*')}$`
      )
    : undefined;
  const pattern = literal ? [{ type: 'string', pattern: glob }] : undefined;
  const inFlight = new Set<Promise<unknown>>();
  const answer = async (request: string, url: string, method: string) => {
    const bucket = buckets.get(harKey(method, url));
    const entry = bucket
      ? bucket.entries[Math.min(bucket.cursor++, bucket.entries.length - 1)]
      : undefined;
    if (entry) {
      const body = bodyOf(entry);
      await client.send('network.provideResponse', {
        request,
        statusCode: entry.response?.status,
        reasonPhrase: entry.response?.statusText || undefined,
        headers: responseHeaders(entry),
        ...(body ? { body } : {}),
      });
      summary.fulfilled++;
    } else if (notFound === 'continue') {
      await client.send('network.continueRequest', { request });
      summary.continued++;
    } else {
      await client.send('network.failRequest', { request });
      summary.aborted++;
    }
  };
  const off = client.on('network.beforeRequestSent', (event: BidiEvent) => {
    const p = event.params;
    if (p.isBlocked !== true || p.context !== context) return;
    const request = (p.request ?? {}) as Record<string, unknown>;
    if (matches && !matches.test(String(request.url))) {
      const pass = client
        .send('network.continueRequest', { request: request.request })
        .catch(() => undefined)
        .finally(() => inFlight.delete(pass));
      inFlight.add(pass);
      return;
    }
    const job = answer(
      String(request.request),
      String(request.url),
      typeof request.method === 'string' ? request.method : 'GET'
    )
      .catch(() => undefined)
      .finally(() => inFlight.delete(job));
    inFlight.add(job);
  });
  const base = {
    phases: ['beforeRequestSent'],
    ...(pattern ? { urlPatterns: pattern } : {}),
  };
  let intercept: string;
  try {
    const reply = await client.send('network.addIntercept', {
      ...base,
      contexts: [context],
    });
    intercept = String(reply.intercept);
  } catch (error) {
    // A Firefox build without per-context intercepts: the session-wide form (answers only this tab's requests).
    if (!/invalid argument|unrecognized|contexts/i.test(String(error))) {
      off();
      throw error;
    }
    try {
      const reply = await client.send('network.addIntercept', base);
      intercept = String(reply.intercept);
    } catch (inner) {
      off();
      throw inner;
    }
  }
  return {
    async stop() {
      off();
      await client
        .send('network.removeIntercept', { intercept }, 5000)
        .catch(() => undefined);
      await Promise.allSettled(inFlight);
      return summary;
    },
  };
}
