// Offline/hybrid HAR network replay for `run` (`plan.routeFromHar`).
// Intercepts matching requests via `Fetch.enable` + `Fetch.requestPaused`, fulfills recorded
// entries from a HAR 1.2 file in call order, and aborts (default) or continues unmatched requests.
import { readFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, join, resolve } from 'node:path';
import type { Payload, Session } from '../cdp-connection.mjs';
import { originAndPath } from '../session-meta.mjs';
import type { HarEntry, HarFile } from './har-types.mjs';

export type HarReplaySpec = {
  file: string;
  urlPattern?: string;
  notFound?: 'abort' | 'continue';
  acknowledge: boolean;
};

export type HarReplaySummary = {
  file: string;
  totalEntries: number;
  fulfilled: number;
  continued: number;
  aborted: number;
  notFound: 'abort' | 'continue';
  artifact: string;
};

const SKIPPED_HEADERS = new Set([
  'content-encoding',
  'content-length',
  'transfer-encoding',
  'connection',
  'keep-alive',
  'set-cookie',
]);

function normalizeHarKey(method: string, rawUrl: string): string {
  const m = (method || 'GET').toUpperCase();
  try {
    const u = new URL(rawUrl);
    u.hash = '';
    return `${m} ${u.href}`;
  } catch {
    return `${m} ${rawUrl}`;
  }
}

function encodeHarBody(entry: HarEntry): string {
  const content = entry.response?.content;
  if (content?.text === undefined || content.text === null) return '';
  const text = content.text;
  if (content.encoding?.toLowerCase() === 'base64') return text;
  return Buffer.from(text, 'utf8').toString('base64');
}

function buildResponseHeaders(
  entry: HarEntry
): { name: string; value: string }[] {
  const out: { name: string; value: string }[] = [];
  let hasContentType = false;
  for (const h of entry.response?.headers ?? []) {
    const rawName = (h.name ?? h.Name ?? '').trim();
    if (!rawName) continue;
    const lower = rawName.toLowerCase();
    if (SKIPPED_HEADERS.has(lower) || lower.startsWith(':')) continue;
    if (lower === 'content-type') hasContentType = true;
    out.push({ name: rawName, value: String(h.value ?? '') });
  }
  const mime = entry.response?.content?.mimeType;
  if (!hasContentType && typeof mime === 'string' && mime.trim()) {
    out.push({ name: 'content-type', value: mime.trim() });
  }
  return out;
}

export async function startHarReplay(
  cdp: Session,
  spec: HarReplaySpec,
  outputDir: string,
  emit: (line: string) => void
) {
  const harPath = isAbsolute(spec.file)
    ? spec.file
    : resolve(process.cwd(), spec.file);
  const parsed = JSON.parse(readFileSync(harPath, 'utf8')) as HarFile;
  const rawEntries = Array.isArray(parsed?.log?.entries)
    ? parsed.log.entries
    : [];
  const buckets = new Map<string, { entries: HarEntry[]; cursor: number }>();
  let totalEntries = 0;

  for (const entry of rawEntries) {
    const url = entry?.request?.url;
    const status = entry?.response?.status;
    if (
      typeof url !== 'string' ||
      !url ||
      typeof status !== 'number' ||
      status < 100 ||
      status > 599
    ) {
      continue;
    }
    // Skip intermediate redirect hops when final responses follow.
    if (status >= 300 && status < 400 && entry.response?.redirectURL) continue;
    const key = normalizeHarKey(entry.request?.method ?? 'GET', url);
    let bucket = buckets.get(key);
    if (!bucket) {
      bucket = { entries: [], cursor: 0 };
      buckets.set(key, bucket);
    }
    bucket.entries.push(entry);
    totalEntries++;
  }

  const notFound = spec.notFound ?? 'abort';
  let fulfilled = 0;
  let continued = 0;
  let aborted = 0;
  const inFlight = new Set<Promise<unknown>>();

  const onPaused = (params: Payload) => {
    const requestId =
      typeof params?.requestId === 'string' ? params.requestId : '';
    const req = params?.request as
      { method?: string; url?: string } | undefined;
    if (!requestId || !req?.url) return;
    const key = normalizeHarKey(req.method ?? 'GET', req.url);
    const bucket = buckets.get(key);
    let task: Promise<unknown>;
    if (bucket && bucket.entries.length > 0) {
      const idx = Math.min(bucket.cursor, bucket.entries.length - 1);
      bucket.cursor++;
      const entry = bucket.entries[idx];
      const responseCode = entry.response?.status ?? 200;
      const responseHeaders = buildResponseHeaders(entry);
      const body = encodeHarBody(entry);
      fulfilled++;
      task = cdp
        .send('Fetch.fulfillRequest', {
          requestId,
          responseCode,
          responseHeaders,
          body,
        })
        .catch(() => {});
    } else if (notFound === 'continue') {
      continued++;
      task = cdp.send('Fetch.continueRequest', { requestId }).catch(() => {});
    } else {
      aborted++;
      task = cdp
        .send('Fetch.failRequest', {
          requestId,
          errorReason: 'BlockedByClient',
        })
        .catch(() => {});
    }
    inFlight.add(task);
    void task.finally(() => inFlight.delete(task));
  };

  cdp.on('Fetch.requestPaused', onPaused);
  await cdp.send('Fetch.enable', {
    patterns: [{ urlPattern: spec.urlPattern || '*', requestStage: 'Request' }],
  });

  return {
    async finish(): Promise<HarReplaySummary> {
      if (inFlight.size) {
        await Promise.allSettled(inFlight);
      }
      cdp.off('Fetch.requestPaused', onPaused);
      await cdp.send('Fetch.disable').catch(() => {});
      const artifact = join(outputDir, 'har-replay.json');
      const summary: HarReplaySummary = {
        file: originAndPath(spec.file) || spec.file,
        totalEntries,
        fulfilled,
        continued,
        aborted,
        notFound,
        artifact,
      };
      writeFileSync(artifact, JSON.stringify(summary, null, 2), {
        mode: 0o600,
      });
      emit(
        `[HAR_REPLAY] entries=${totalEntries} fulfilled=${fulfilled} continued=${continued} aborted=${aborted}`
      );
      return summary;
    },
  };
}
