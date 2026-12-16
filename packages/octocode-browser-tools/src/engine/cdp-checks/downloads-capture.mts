// In-plan download observer for `run` (`plan.observe.downloads: true`).
// Stages browser downloads into a private `.downloads-staging-*` folder, waits briefly at plan
// completion for any in-flight downloads, moves completed files into `<outputDir>/downloads/`
// with mode 0600, computes SHA-256 digests, and records `downloads-index.json`.
import {
  chmodSync,
  createReadStream,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  renameSync,
  rmSync,
} from 'node:fs';
import { createHash } from 'node:crypto';
import { dirname, join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Payload, Session } from '../cdp-connection.mjs';
import { errorMessage } from '../error-message.mjs';
import { sanitizeName, saveIndex } from './evidence-io.mjs';

/** How long the observer stays quiet after the last download event before it stops waiting. */
const SETTLE_MS = 300;

export type CapturedDownloadRow = {
  url: string;
  suggestedFilename: string;
  file?: string;
  bytes?: number;
  sha256?: string;
  state: 'completed' | 'canceled' | 'timeout';
  error?: string;
};

export type DownloadedFile = {
  file: string;
  suggestedFilename: string;
  url?: string;
  bytes: number;
};

/** The completed, stored downloads as the reply rows an agent reads first (absolute `file`). */
export function downloadedFilesOf(
  rows: CapturedDownloadRow[],
  outputDir: string
): DownloadedFile[] {
  return rows.flatMap(row =>
    row.state === 'completed' && row.file && typeof row.bytes === 'number'
      ? [
          {
            file: join(outputDir, row.file),
            suggestedFilename: row.suggestedFilename,
            ...(row.url ? { url: row.url } : {}),
            bytes: row.bytes,
          },
        ]
      : []
  );
}

type TrackedDownload = {
  guid: string;
  url: string;
  suggestedFilename: string;
  state: 'inProgress' | 'completed' | 'canceled';
  receivedBytes: number;
  totalBytes: number;
  filePath?: string;
};

export async function startPlanDownloads(
  cdp: Session,
  outputDir: string,
  emit: (line: string) => void
) {
  const dir = join(outputDir, 'downloads');
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const staging = mkdtempSync(join(outputDir, '.downloads-staging-'));
  const downloads = new Map<string, TrackedDownload>();
  let lastEventAt = Date.now();

  const begun = (p: Payload) => {
    const guid = typeof p?.guid === 'string' ? p.guid : '';
    lastEventAt = Date.now();
    if (!guid || downloads.has(guid)) return;
    downloads.set(guid, {
      guid,
      url: typeof p?.url === 'string' ? p.url : '',
      suggestedFilename:
        typeof p?.suggestedFilename === 'string' ? p.suggestedFilename : '',
      state: 'inProgress',
      receivedBytes: 0,
      totalBytes: 0,
    });
  };
  const progress = (p: Payload) => {
    const guid = typeof p?.guid === 'string' ? p.guid : '';
    const d = downloads.get(guid);
    if (!d) return;
    lastEventAt = Date.now();
    if (typeof p?.receivedBytes === 'number') d.receivedBytes = p.receivedBytes;
    if (typeof p?.totalBytes === 'number') d.totalBytes = p.totalBytes;
    if (typeof p?.filePath === 'string') d.filePath = p.filePath;
    if (p?.state === 'completed' || p?.state === 'canceled') d.state = p.state;
  };

  for (const domain of ['Browser', 'Page']) {
    cdp.on(`${domain}.downloadWillBegin`, begun);
    cdp.on(`${domain}.downloadProgress`, progress);
  }
  const removeListeners = () => {
    for (const domain of ['Browser', 'Page']) {
      cdp.off(`${domain}.downloadWillBegin`, begun);
      cdp.off(`${domain}.downloadProgress`, progress);
    }
  };
  const dropStaging = () => {
    try {
      rmSync(staging, { recursive: true, force: true, maxRetries: 3 });
    } catch {
      // Leave partial staging folder untouched if Chrome still holds a handle.
    }
  };

  let method = 'Browser.setDownloadBehavior';
  let behavior: 'allowAndName' | 'allow' = 'allowAndName';
  try {
    await cdp.send(method, {
      behavior,
      downloadPath: staging,
      eventsEnabled: true,
    });
  } catch {
    method = 'Page.setDownloadBehavior';
    behavior = 'allow';
    await cdp
      .send(method, { behavior, downloadPath: staging })
      .then(() => cdp.send('Page.enable'))
      .catch(() => {});
  }

  return {
    async finish(): Promise<CapturedDownloadRow[]> {
      // A download the last step started may begin a moment after the step returns: wait until
      // none is in flight and no download event arrived for a quiet window, at most 3s.
      const started = Date.now();
      const waitEnd = started + 3000;
      while (
        Date.now() < waitEnd &&
        ([...downloads.values()].some(d => d.state === 'inProgress') ||
          Date.now() - Math.max(lastEventAt, started) < SETTLE_MS)
      ) {
        await sleep(40);
      }
      await cdp
        .send(method, { behavior: 'default', eventsEnabled: false })
        .catch(() => {});
      removeListeners();

      if (!downloads.size) {
        dropStaging();
        return [];
      }

      const rows: CapturedDownloadRow[] = [];
      const taken = new Set<string>();
      const suggestedCounts = new Map<string, number>();
      for (const d of downloads.values()) {
        suggestedCounts.set(
          d.suggestedFilename,
          (suggestedCounts.get(d.suggestedFilename) ?? 0) + 1
        );
      }
      const stagedFile = (name: string | undefined) => {
        if (!name) return undefined;
        const file = resolve(staging, name);
        if (dirname(file) !== resolve(staging)) return undefined;
        try {
          return lstatSync(file).isFile() ? file : undefined;
        } catch {
          return undefined;
        }
      };

      for (const d of downloads.values()) {
        const row: CapturedDownloadRow = {
          url: d.url,
          suggestedFilename: d.suggestedFilename,
          state: d.state === 'inProgress' ? 'timeout' : d.state,
        };
        if (row.state === 'completed') {
          try {
            const stored = [
              stagedFile(d.filePath),
              behavior === 'allowAndName' ? stagedFile(d.guid) : undefined,
              behavior === 'allow' &&
              suggestedCounts.get(d.suggestedFilename) === 1
                ? stagedFile(d.suggestedFilename)
                : undefined,
            ].find(f => f !== undefined);
            if (!stored)
              throw new Error(
                'no unique staged file matched this download GUID'
              );
            let name = sanitizeName(d.suggestedFilename, 'download');
            for (
              let i = 2;
              taken.has(name) ||
              (existsSync(join(dir, name)) && join(dir, name) !== stored);
              i++
            ) {
              name = `${i}-${sanitizeName(d.suggestedFilename, 'download')}`;
            }
            taken.add(name);
            if (stored !== join(dir, name)) renameSync(stored, join(dir, name));
            const file = join(dir, name);
            row.file = `downloads/${name}`;
            chmodSync(file, 0o600);
            const hash = createHash('sha256');
            let bytes = 0;
            for await (const chunk of createReadStream(file)) {
              hash.update(chunk);
              bytes += chunk.length;
            }
            row.bytes = bytes;
            row.sha256 = hash.digest('hex');
          } catch (error) {
            row.error = errorMessage(error);
          }
        }
        rows.push(row);
      }
      if (!readdirSync(staging).length) dropStaging();
      const index = saveIndex(outputDir, 'downloads-index.json', rows);
      emit(`[ARTIFACT] DOWNLOADS_INDEX ${index}`);
      for (const r of rows) {
        if (r.file) emit(`[ARTIFACT] DOWNLOAD_FILE ${join(outputDir, r.file)}`);
      }
      return rows;
    },
  };
}
