// dev-check on Firefox: load a dev-server URL in a fresh tab and report console errors, uncaught exceptions,
// 4xx/5xx and failed requests, a HAR, a screenshot and load metrics, as the markers Chrome's check emits.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { errorMessage } from '../error-message.mjs';
import type { BidiClient } from './bidi.mjs';
import { DialogHandler, DISMISS } from './dialog.mjs';
import { EventLog, OBSERVED_EVENTS } from './events.mjs';
import { writeObservation } from './network.mjs';
import { FfPage } from './page.mjs';
import { urlRefusal } from './url-policy.mjs';

export type DevCheckOptions = {
  url: string;
  waitUntil?: string;
  idleMs?: number;
  timeoutMs?: number;
  fullPage?: boolean;
  /** Open a tab for the check (closed after unless keepTab); false checks the selected tab. */
  ownTab: boolean;
  keepTab?: boolean;
};

const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
const WAIT_UNTIL = ['load', 'domcontentloaded', 'networkidle'];

/** The dev-check options of `check dev-check` (DEV_* options) or of the dev-check command flags. */
export function devCheckOptions(
  source: Record<string, unknown>,
  ownTab: boolean
): DevCheckOptions {
  const url = source.DEV_URL ?? source.url;
  if (typeof url !== 'string' || !url)
    throw new Error('dev-check needs DEV_URL (the page to check)');
  const picked = source.DEV_WAIT_UNTIL ?? source.waitUntil;
  const waitUntil = typeof picked === 'string' ? picked : 'load';
  if (!WAIT_UNTIL.includes(waitUntil))
    throw new Error(`DEV_WAIT_UNTIL must be ${WAIT_UNTIL.join(', ')}`);
  const number = (value: unknown) =>
    value === undefined ? undefined : Number(value);
  return {
    url,
    waitUntil,
    idleMs: number(source.DEV_IDLE_MS ?? source.idleMs),
    timeoutMs: number(source.DEV_TIMEOUT_MS ?? source.timeoutMs),
    fullPage:
      source.SHOT_FULL === true ||
      source.SHOT_FULL === '1' ||
      source.fullPage === true,
    ownTab,
    keepTab: source.keepTab === true,
  };
}

const METRICS = `JSON.stringify((() => {
  const nav = performance.getEntriesByType('navigation')[0];
  const paint = Object.fromEntries(performance.getEntriesByType('paint').map(p => [p.name, Math.round(p.startTime)]));
  const resources = performance.getEntriesByType('resource');
  return {
    title: document.title, url: location.href, readyState: document.readyState,
    domContentLoadedMs: nav ? Math.round(nav.domContentLoadedEventEnd) : null,
    loadMs: nav ? Math.round(nav.loadEventEnd) : null,
    firstContentfulPaintMs: paint['first-contentful-paint'] ?? null,
    resources: resources.length,
    transferBytes: resources.reduce((n, r) => n + (r.transferSize || 0), 0),
  };
})())`;

/** Waits until no request has been in flight or started for idleMs, or the deadline passes. */
async function settle(events: EventLog, idleMs: number, deadline: number) {
  let quietSince = Date.now();
  let seen = events.requests.size;
  while (Date.now() < deadline) {
    const open = events.network().filter(r => r.endedMs === undefined).length;
    if (events.requests.size !== seen || open) {
      seen = events.requests.size;
      quietSince = Date.now();
    }
    if (Date.now() - quietSince >= idleMs) return;
    await sleep(50);
  }
}

/** Runs dev-check; returns the process exit code. */
export async function devCheck(
  client: BidiClient,
  selected: string,
  options: DevCheckOptions,
  outputDir: string,
  log: (line: string) => void,
  version?: string
): Promise<number> {
  const refused = urlRefusal(options.url, 'dev-check url');
  if (refused) throw new Error(refused);
  const timeoutMs = options.timeoutMs ?? 30000;
  const started = Date.now();
  const deadline = started + timeoutMs;
  let context = selected;
  let created = false;
  if (options.ownTab) {
    const tab = (await client.send('browsingContext.create', {
      type: 'tab',
      background: false,
    })) as { context: string };
    context = tab.context;
    created = true;
  }
  const events = await EventLog.start(client, context, OBSERVED_EVENTS);
  const dialogs = new DialogHandler(client, context, log);
  dialogs.answer = DISMISS;
  dialogs.attach(events);
  try {
    let loaded = true;
    try {
      await client.send(
        'browsingContext.navigate',
        {
          context,
          url: options.url,
          wait:
            options.waitUntil === 'domcontentloaded'
              ? 'interactive'
              : 'complete',
        },
        timeoutMs
      );
    } catch (error) {
      loaded = false;
      log(`[FINDING] PAGE_LOAD_TIMEOUT ${errorMessage(error)}`);
    }
    const idle =
      options.idleMs ?? (options.waitUntil === 'networkidle' ? 500 : 300);
    await settle(events, idle, deadline);
    const page = new FfPage(client, context, () => Date.now() + 10000);
    const metrics = JSON.parse(
      String(await page.evaluate(METRICS).catch(() => '{}'))
    ) as Record<string, unknown>;
    let screenshot: string | undefined;
    try {
      const shot = (await page.raw('browsingContext.captureScreenshot', {
        format: { type: 'image/png' },
        ...(options.fullPage ? { origin: 'document' } : {}),
      })) as { data: string };
      screenshot = join(outputDir, 'dev-check-screenshot.png');
      const bytes = Buffer.from(shot.data, 'base64');
      writeFileSync(screenshot, bytes, { mode: 0o600 });
      log(`[ARTIFACT] PAGE_SCREENSHOT ${screenshot}`);
    } catch (error) {
      log(`[FINDING] SCREENSHOT_FAILED ${errorMessage(error)}`);
    }
    const observed = writeObservation(events, outputDir, log, version);
    const issues =
      observed.httpErrors +
      observed.failed +
      observed.consoleErrors +
      observed.exceptions;
    const report = {
      ok: loaded && issues === 0,
      url: options.url,
      finalUrl: metrics.url ?? options.url,
      engine: 'firefox',
      waitUntil: options.waitUntil ?? 'load',
      elapsedMs: Date.now() - started,
      metrics,
      requests: observed.requests,
      httpErrors: observed.httpErrors,
      failedRequests: observed.failed,
      consoleErrors: observed.consoleErrors,
      uncaughtExceptions: observed.exceptions,
      har: observed.har,
      ...(screenshot ? { screenshot } : {}),
    };
    const file = join(outputDir, 'dev-check.json');
    writeFileSync(file, `${JSON.stringify(report, null, 2)}\n`, {
      mode: 0o600,
    });
    log(`[ARTIFACT] DEV_CHECK ${file}`);
    log(
      `[METRIC] DEV_CHECK ok=${report.ok} issues=${issues} elapsedMs=${report.elapsedMs} loadMs=${JSON.stringify(metrics.loadMs ?? 'n/a')} fcpMs=${JSON.stringify(metrics.firstContentfulPaintMs ?? 'n/a')} requests=${observed.requests}`
    );
    return loaded ? 0 : 1;
  } finally {
    await events.stop();
    if (created && !options.keepTab)
      await client
        .send('browsingContext.close', { context })
        .catch(() => undefined);
  }
}
