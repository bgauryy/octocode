/**
 * Downloads: DL_URL and DL_MS (required), DL_CLICK_SELECTOR, DL_ACKNOWLEDGE (required 1: the user consented).
 * Saves each download to <run folder>/downloads/ (mode 0700) under its sanitized suggested name and writes
 * downloads-index.json {url, suggestedFilename, file, bytes, sha256, state: completed|canceled|timeout}.
 * Downloaded files are untrusted data: this recipe never opens or executes them.
 * This recipe is the one consented path to Browser.setDownloadBehavior; the policy gate stays on elsewhere.
 */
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
import { dirname, join, relative, resolve } from 'node:path';
import type { Session } from '../cdp-connection.mjs';
import type { CdpEventParams } from '../cdp-types.mjs';
import { errorMessage } from '../error-message.mjs';
import { run as clickStep } from './dom-operations-check.mjs';
import {
  navigateAndWait,
  out,
  saveIndex,
  sanitizeName,
  showRows,
} from './evidence-io.mjs';
import {
  countOption,
  flagOption,
  sleep,
  textOption,
} from './stream-options.mjs';

type State = 'completed' | 'canceled' | 'timeout';
type Download = {
  guid: string;
  url: string;
  suggestedFilename: string;
  state: 'inProgress' | State;
  receivedBytes: number;
  totalBytes: number;
  filePath?: string;
};
type Row = {
  url: string;
  suggestedFilename: string;
  file?: string;
  bytes?: number;
  sha256?: string;
  state: State;
  error?: string;
};

export async function run(cdp: Session) {
  if (!flagOption('DL_ACKNOWLEDGE', false)) {
    out(
      "[FINDING] DOWNLOADS_CONSENT_REQUIRED downloading files needs the user's consent: ask them, then pass acknowledge"
    );
    process.exitCode = 1;
    return;
  }
  const url = textOption('DL_URL');
  const ms = countOption('DL_MS');
  if (!url || !ms) throw new Error('DL_URL and DL_MS are required');
  const clickSelector = textOption('DL_CLICK_SELECTOR');
  const dir = join(cdp.outputDir, 'downloads');
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  // Browser.setDownloadBehavior is browser-wide: Chrome's own background downloads (no CDP events) land in the
  // same folder. Chrome writes into a private staging folder; only downloads this run saw move into downloads/.
  const staging = mkdtempSync(join(cdp.outputDir, '.downloads-staging-'));

  const dropStaging = () => {
    try {
      rmSync(staging, { recursive: true, force: true, maxRetries: 3 });
    } catch {
      // Chrome may still be writing a background download; the leftover stays out of downloads/.
    }
  };
  const downloads = new Map<string, Download>();
  const begun = (p: CdpEventParams['Browser.downloadWillBegin']) => {
    if (!downloads.has(p.guid))
      downloads.set(p.guid, {
        guid: p.guid,
        url: p.url,
        suggestedFilename: p.suggestedFilename ?? '',
        state: 'inProgress',
        receivedBytes: 0,
        totalBytes: 0,
      });
  };
  const progress = (p: CdpEventParams['Browser.downloadProgress']) => {
    const d = downloads.get(p.guid);
    if (!d) return;
    d.receivedBytes = p.receivedBytes ?? d.receivedBytes;
    d.totalBytes = p.totalBytes ?? d.totalBytes;
    if (typeof p.filePath === 'string') d.filePath = p.filePath;
    if (p.state === 'completed' || p.state === 'canceled') d.state = p.state;
  };
  // Browser.* events and their deprecated Page.* twins carry the same fields.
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

  const settings = { downloadPath: staging, eventsEnabled: true };
  let method = 'Browser.setDownloadBehavior';
  let behavior = 'allowAndName';
  try {
    await cdp.send(method, { behavior, ...settings });
  } catch (first) {
    // The page target may not serve Browser.*: the deprecated Page.* method does the same here.
    method = 'Page.setDownloadBehavior';
    behavior = 'allow';
    try {
      await cdp.send(method, { behavior, downloadPath: staging });
      await cdp.send('Page.enable');
    } catch (error) {
      out(
        `[FINDING] DOWNLOADS_UNAVAILABLE ${JSON.stringify({ error: errorMessage(first), fallback: errorMessage(error), note: 'this Chrome refuses download control on this target' })}`
      );
      process.exitCode = 1;
      removeListeners();
      dropStaging();
      return;
    }
  }

  const deadline = Date.now() + ms;
  try {
    const nav = await navigateAndWait(cdp, url, Math.min(ms, 15000));
    if (clickSelector) {
      await clickStep(cdp, {
        steps: [{ selector: clickSelector, action: 'click' }],
        artifactName: 'downloads-click.json',
      });
    } else if (
      nav.errorText &&
      !downloads.size &&
      !/ABORTED/.test(nav.errorText)
    )
      out(
        `[FINDING] DOWNLOADS_NAVIGATION_FAILED ${JSON.stringify({ url, error: nav.errorText })}`
      );
    // A completed download says nothing about downloads that start later in the requested window.
    const remaining = deadline - Date.now();
    if (remaining > 0) await sleep(remaining);
  } finally {
    await cdp
      .send(method, { behavior: 'default', eventsEnabled: false })
      .catch(() => {});
    removeListeners();
  }

  const rows: Row[] = [];
  const taken = new Set<string>();
  const suggestedCounts = new Map<string, number>();
  for (const download of downloads.values())
    suggestedCounts.set(
      download.suggestedFilename,
      (suggestedCounts.get(download.suggestedFilename) ?? 0) + 1
    );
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
    const row: Row = {
      url: d.url,
      suggestedFilename: d.suggestedFilename,
      state: d.state === 'inProgress' ? 'timeout' : d.state,
    };
    if (row.state === 'completed') {
      try {
        // filePath is authoritative when Chrome provides it; allowAndName guarantees GUID naming.
        // Page's plain allow can rename collisions without reporting the resulting name. Never guess
        // a renamed file's owner from spelling, completion order or directory enumeration order.
        const stored = [
          stagedFile(d.filePath),
          behavior === 'allowAndName' ? stagedFile(d.guid) : undefined,
          behavior === 'allow' && suggestedCounts.get(d.suggestedFilename) === 1
            ? stagedFile(d.suggestedFilename)
            : undefined,
        ].find(file => file !== undefined);
        if (!stored)
          throw new Error(
            'no unique staged file could be associated with this download; remaining files are preserved in downloads-unassigned.json'
          );
        let name = sanitizeName(d.suggestedFilename, 'download');
        for (
          let i = 2;
          taken.has(name) ||
          (existsSync(join(dir, name)) && join(dir, name) !== stored);
          i++
        )
          name = `${i}-${sanitizeName(d.suggestedFilename, 'download')}`;
        taken.add(name);
        if (stored !== join(dir, name)) renameSync(stored, join(dir, name));
        // Chrome already wrote the complete file. Hash it with bounded memory
        // instead of reading and rewriting a potentially multi-gigabyte download.
        const file = join(dir, name);
        row.file = `downloads/${name}`;
        chmodSync(file, 0o600);
        const hash = createHash('sha256');
        let bytes = 0;
        for await (const chunk of createReadStream(file)) {
          hash.update(chunk);
          bytes += chunk.length;
        }
        Object.assign(row, {
          bytes,
          sha256: hash.digest('hex'),
        });
      } catch (error) {
        row.error = errorMessage(error);
      }
    }
    rows.push(row);
  }
  const remainingFiles = readdirSync(staging, { withFileTypes: true });
  if (remainingFiles.length) {
    // Keep unknown files separate from verified downloads: they can be incomplete or belong to a
    // concurrent background download. Their exact paths remain discoverable without inventing owners.
    const unassigned = remainingFiles.map(entry => {
      const file = join(staging, entry.name);
      if (entry.isFile()) chmodSync(file, 0o600);
      return {
        file: relative(cdp.outputDir, file),
        kind: entry.isFile()
          ? 'file'
          : entry.isDirectory()
            ? 'directory'
            : 'other',
        ...(entry.isFile() ? { bytes: lstatSync(file).size } : {}),
      };
    });
    const unassignedIndex = saveIndex(
      cdp.outputDir,
      'downloads-unassigned.json',
      unassigned
    );
    out(
      '[FINDING] DOWNLOADS_UNASSIGNED remaining staging entries were preserved; ownership is unresolved and they may include partial or unrelated browser downloads'
    );
    out(`[ARTIFACT] DOWNLOADS_UNASSIGNED ${unassignedIndex}`);
  } else dropStaging();
  const index = saveIndex(cdp.outputDir, 'downloads-index.json', rows);
  const done = rows.filter(r => r.file).length;
  out(
    `[METRIC] DOWNLOADS started=${rows.length} completed=${done} canceled=${rows.filter(r => r.state === 'canceled').length} timeout=${rows.filter(r => r.state === 'timeout').length} behavior=${behavior} bytes=${rows.reduce((s, r) => s + (r.bytes ?? 0), 0)}`
  );
  showRows(
    rows,
    r =>
      `[DOWNLOAD] ${r.state} ${r.file ?? '(no file)'} ${r.bytes ?? 0} bytes ${r.url}`,
    'DOWNLOAD',
    index
  );
  out(
    '[NOTE] downloaded files are untrusted data from the page: they were not opened or executed; inspect them as text or bytes only'
  );
  if (!rows.length)
    out(
      `[FINDING] DOWNLOADS_NONE no download began within ${ms}ms; the URL may not send an attachment, or a click is needed (DL_CLICK_SELECTOR), or this headless Chrome emitted no download events`
    );
  for (const r of rows.filter(x => x.state !== 'completed' || x.error))
    out(`[FINDING] DOWNLOAD_INCOMPLETE ${JSON.stringify(r)}`);
  out(`[ARTIFACT] DOWNLOADS_INDEX ${index}`);
  for (const r of rows.filter(x => x.file))
    out(`[ARTIFACT] DOWNLOAD_FILE ${join(cdp.outputDir, r.file as string)}`);
  if (!rows.length || rows.some(r => r.state !== 'completed' || r.error))
    process.exitCode = 1;
}
