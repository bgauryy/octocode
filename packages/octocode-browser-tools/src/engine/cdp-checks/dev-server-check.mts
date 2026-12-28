import { existsSync, readFileSync } from 'fs';
import { join } from 'path';
import type { RunnerSession } from '../cdp-runner-session.mjs';
import { capturedFailure, errorMessage } from '../error-message.mjs';
import type { UnansweredCall } from '../target-events.mjs';
import { spender } from '../target-events.mjs';
import { createSourceMapResolver } from '../sourcemap-resolver.mjs';
import { run as monitor } from './live-har-monitor.mjs';
import { run as screenshot, tileFile } from './page-screenshot.mjs';
import type { MonitorEvent } from './live-har-format.mjs';
import { pageOutcome } from './navigation-outcome.mjs';
import { createWebMcpObserver, formatWebMcpLine } from './webmcp-observer.mjs';
import {
  CAPTURE_BOUND_MS,
  captureSetup,
  printCaptureGaps,
  runStart,
} from './live-har-wait.mjs';
import { safeUrl } from './live-har-format.mjs';

// dev-check: load DEV_URL in the attached (fresh) tab with console, network and
// source-map listeners already on, wait for load or network idle up to
// DEV_TIMEOUT_MS, then save dev-check.json and a screenshot (SHOT_* apply).
// On a reused tab, entries Chrome replays from earlier loads are listed under
// beforeWindow, never among this check's errors and warnings.
//   DEV_WAIT_UNTIL  load (default) | networkIdle
//   DEV_IDLE_MS     quiet window for networkIdle (default 500)
//   DEV_TIMEOUT_MS  wait ceiling (default 30000) from the check's start (from the runner's
//                   readiness check of a tab it opened, which waits within it); evidence so far
//                   is kept. No phase (setup, the window, bodies, worker audits, source maps,
//                   cleanup) waits for an answer past it; source maps still loading then are
//                   listed in unresolvedSourceMaps. A setup call (Debugger, the network
//                   capture's domains, related targets, navigation) unanswered there ends setup:
//                   the check reports what it has, settled false, the call in unanswered, and
//                   setupUnfinished says why the page was not loaded or read (nothing is
//                   evaluated in it, the in-page WebMCP discovery included). An unanswered
//                   WebMCP setup call is listed too; settled does not depend on it. Each row
//                   names who sent it (by); a call sent once the bound was spent has spentBy
//                   (the wait in progress when the deadline passed). The screenshot and the
//                   page's URL and title are core evidence: read right after the window and its
//                   cleanup, before the optional work (source maps still loading, the in-page
//                   WebMCP discovery, WebMCP.disable), in the time left: none left (or no answer
//                   by then) leaves them out, and screenshotSkipped / pageNotRead say why. Every call after setup goes through the capture's
//                   session: none waits past the bound; a cleanup call (WebMCP.disable
//                   included) unanswered at the bound is listed in unanswered; one the bound was
//                   spent before is not sent (cleanup is written without waiting) and is listed
//                   too. A related target that attaches paused once the bound is spent is still
//                   released (target-events), listed as cleanup not awaited until this check
//                   writes its reply (its work after the monitor included); one released after
//                   that is not in the reply. A closed CDP
//                   connection is named once (connectionClosed, with its phase and what closed
//                   it); what was captured before is kept. The reply states settled and the
//                   counts once ([METRIC] dev-check), as dev-check.json holds them.
// On a reused tab, only the source maps of the checked document are waited for and listed.

type CallFrame = {
  functionName?: string;
  scriptId?: string;
  url?: string;
  lineNumber: number;
  columnNumber: number;
};
type Maps = Awaited<ReturnType<typeof createSourceMapResolver>>;

const whole = (name: string, fallback: number) => {
  const value = Number(process.env[name] ?? fallback);
  if (!Number.isSafeInteger(value) || value < 0)
    throw new Error(`Invalid ${name}`);
  return value;
};

/** CDP frames are 0-based; reported positions, generated and original, are 1-based. */
const stack = (maps: Maps, frames: unknown) =>
  Array.isArray(frames)
    ? frames.map((frame: CallFrame) => {
        const original = frame.scriptId
          ? maps.resolve(frame.scriptId, frame.lineNumber, frame.columnNumber)
          : null;
        return {
          function: frame.functionName || null,
          url: frame.url ?? null,
          line: frame.lineNumber + 1,
          column: frame.columnNumber + 1,
          ...(original
            ? {
                original: {
                  source: original.source,
                  line: original.line,
                  column: original.col + 1,
                  name: original.name,
                },
              }
            : {}),
        };
      })
    : [];

/** One console, browser-log or exception event as a report row, at the time Chrome logged it. */
const message = (maps: Maps, event: MonitorEvent) => ({
  at: event.loggedAt ?? event.at,
  kind: event.kind,
  level: event.kind === 'exception' ? 'error' : event.type,
  ...(event.source ? { source: event.source } : {}),
  message:
    typeof event.message === 'string'
      ? event.message
      : JSON.stringify(event.message ?? ''),
  ...(event.url ? { url: event.url } : {}),
  stack: stack(maps, event.stack),
});

/** Tile files page-screenshot recorded in its manifest (none when it saved none). */
function screenshotFiles(cdp: RunnerSession): string[] {
  const file = join(cdp.outputDir, 'screenshot-manifest.json');
  if (!existsSync(file)) return [];
  const manifest = JSON.parse(readFileSync(file, 'utf8'));
  return manifest.tiles.map((tile: { file: string }) => tileFile(tile.file));
}

const CLOSED = 'the connection closed (see connectionClosed)';

/** The run's bound (DEV_TIMEOUT_MS, from its start): the runner's work on a tab it opened shares it. */
export const bound = () => whole('DEV_TIMEOUT_MS', CAPTURE_BOUND_MS);

export async function run(cdp: RunnerSession) {
  const url = process.env.DEV_URL ?? '';
  if (!/^https?:\/\/\S+$/.test(url)) throw new Error('DEV_URL needs http(s)');
  const waitUntil =
    process.env.DEV_WAIT_UNTIL === 'networkIdle' ? 'networkIdle' : 'load';
  const timeoutMs = bound();
  // The run's start: the runner's work on a tab it opened is within DEV_TIMEOUT_MS too.
  const started = runStart(cdp);
  // One bound for every phase: setup, the window and each wait for an answer after it.
  const deadline = started + timeoutMs;
  // Setup of the source maps and the network capture shares the bound: one call unanswered there
  // ends setup, and the check reports what it has.
  const setup = captureSetup(cdp, deadline);
  // Debugger.scriptParsed must be observed from the first script on. Map loads go through the
  // capture's session: none waits past the bound.
  const maps = await createSourceMapResolver(setup.session('sourceMaps'), {
    deadline,
    setup: setup.for('sourceMaps'),
  });
  const webmcp = createWebMcpObserver(true);
  if (!setup.spent()) await webmcp.attach(cdp, setup.bound);
  // Setup spent the bound: the page was not loaded and Chrome left setup unanswered, so there is
  // no page to show or read, and nothing is evaluated in it.
  const loadedPage = () => !setup.stopped();
  // The screenshot and the page read wait no later than the bound: why one is missing is said.
  const noTime = () =>
    `DEV_TIMEOUT_MS was spent before it by ${spender(setup.bound) ?? 'the steps before it'}`;
  /** Why a read of the page cannot run now: the connection closed, or no time is left. */
  const skipped = () =>
    setup.closed() ? CLOSED : Date.now() >= deadline ? noTime() : undefined;
  let screenshotSkipped: string | undefined;
  let pageNotRead: string | undefined;
  let page: { result?: { value?: { url?: string; title?: string } } } = {};
  /**
   * The core evidence (the screenshot, the page's URL and title), read with the monitor's own page
   * read and before any optional work (source maps, WebMCP discovery and its cleanup): a stuck
   * optional call costs only its own row.
   */
  async function readPage() {
    if (!loadedPage()) return;
    screenshotSkipped = skipped();
    if (!screenshotSkipped)
      try {
        await screenshot(setup.session('screenshot'), process.env, {
          deadline,
        });
      } catch (error) {
        // A failure the bound or the closed connection explains is a skip; any other is an error.
        if (!capturedFailure(error)) throw error;
        screenshotSkipped = setup.closed()
          ? CLOSED
          : `not finished within DEV_TIMEOUT_MS: ${errorMessage(error)}`;
      }
    pageNotRead = skipped();
    if (!pageNotRead)
      try {
        page = await setup.session().send('Runtime.evaluate', {
          expression: '({ url: location.href, title: document.title })',
          returnByValue: true,
        });
      } catch (error) {
        if (!capturedFailure(error)) throw error;
        pageNotRead = setup.closed() ? CLOSED : 'no answer by DEV_TIMEOUT_MS';
      }
  }
  const observed = await monitor(cdp, {
    url,
    monitorMs: timeoutMs,
    waitUntil,
    idleMs: whole('DEV_IDLE_MS', 500),
    deadline,
    setup,
    maps,
    readPage,
  });
  // Optional work, after the core evidence: source maps still loading, the in-page WebMCP
  // discovery and WebMCP.disable (cleanup). Each waits no later than the bound, and what does not
  // answer is named.
  await setup.wait('source maps still loading', maps.loads());
  // Maps still loading at the bound: their stacks keep generated positions.
  const unresolvedSourceMaps = maps.loading().map(safeUrl);
  // The in-page WebMCP discovery evaluates script in the page: only on a page this check loaded.
  // Both it and WebMCP.disable (cleanup) go through the capture's session.
  const viaCapture = setup.session('WebMCP');
  if (loadedPage()) await webmcp.syncFallback(viaCapture);
  const webmcpTools = webmcp.summaries();
  await webmcp.dispose(viaCapture);
  const entries = observed.events.filter(e =>
    ['console', 'log', 'exception'].includes(e.kind)
  );
  const messages = entries
    .filter(e => !e.beforeWindow)
    .map(event => message(maps, event));
  const beforeWindow = entries
    .filter(e => e.beforeWindow)
    .map(event => message(maps, event));
  const setupUnfinished = loadedPage()
    ? undefined
    : `setup did not finish ${setup.closed() ? 'before the connection closed (see connectionClosed)' : 'within DEV_TIMEOUT_MS (see unanswered)'}: the page was not loaded or read, so there is no screenshot, final URL or title, and no in-page WebMCP discovery ran (webmcpTools lists only tools Chrome announced over CDP)`;
  const tiles = loadedPage() ? screenshotFiles(cdp) : [];
  // A closure first seen after the monitor printed its gaps (by the screenshot, the page read or
  // WebMCP) is named here.
  const connectionClosed = setup.closed();
  // Every call of this check Chrome did not answer by the bound, or that went unsent or unawaited
  // after it (WebMCP's setup, then the capture's, a related target released during the work above
  // included), read as the reply is written and printed here only: one list, one count. A release
  // after the reply is written is not in it.
  const unanswered: UnansweredCall[] = [
    ...webmcp.unanswered(),
    ...setup.unanswered(),
  ];
  printCaptureGaps({
    sharedWorkersNotCaptured: [],
    unobserved: [],
    unanswered,
    ...(connectionClosed && !observed.connectionClosed
      ? { connectionClosed }
      : {}),
  });
  const outcome = pageOutcome(url, {
    navigation: observed.navigation ?? { error: null, document: null },
    page: {
      url: page.result?.value?.url ?? null,
      title: page.result?.value?.title ?? null,
    },
  });
  const errors = [
    ...outcome.navigationErrors,
    ...messages.filter(m => m.level === 'error'),
  ];
  const warnings = messages.filter(m => m.level === 'warning');
  const failedRequests = observed.summary.failures;
  const settled = observed.settled && !connectionClosed;
  const counts = {
    errors: errors.length,
    warnings: warnings.length,
    failedRequests: failedRequests.length,
    requests: observed.summary.counts.requests,
    beforeWindow: beforeWindow.length,
    ...(observed.sharedWorkersNotCaptured.length
      ? { sharedWorkersNotCaptured: observed.sharedWorkersNotCaptured.length }
      : {}),
    ...(observed.unobserved.length
      ? { unobserved: observed.unobserved.length }
      : {}),
    ...(unanswered.length ? { unanswered: unanswered.length } : {}),
    ...(unresolvedSourceMaps.length
      ? { unresolvedSourceMaps: unresolvedSourceMaps.length }
      : {}),
  };
  const saved = cdp.saveArtifact('dev-check.json', {
    url,
    ...(setupUnfinished ? { setupUnfinished } : {}),
    document: outcome.document,
    finalUrl: outcome.finalUrl,
    title: outcome.title,
    targetId: cdp.targetInfo.id,
    waitUntil,
    settled,
    loaded: observed.loaded,
    ...(connectionClosed ? { connectionClosed } : {}),
    ...(screenshotSkipped ? { screenshotSkipped } : {}),
    ...(pageNotRead ? { pageNotRead } : {}),
    // Unanswered when the network window closed; monitoredMs is that window, elapsedMs the whole check.
    pendingRequests: observed.pending,
    // A worker's script answered to a target this check does not observe (a shared worker): apart.
    ...(observed.answeredElsewhere
      ? { answeredElsewhereRequests: observed.answeredElsewhere }
      : {}),
    // Related sources the window could not observe throughout: why settled is false.
    ...(observed.unobserved.length ? { unobserved: observed.unobserved } : {}),
    // Shared workers whose requests are not all in this check, each named once with the reason.
    ...(observed.sharedWorkersNotCaptured.length
      ? { sharedWorkersNotCaptured: observed.sharedWorkersNotCaptured }
      : {}),
    // Setup and cleanup calls Chrome had not answered at the bound (WebMCP ones do not change settled).
    ...(unanswered.length ? { unanswered } : {}),
    // Source maps still loading at the bound: stacks from those scripts stay generated.
    ...(unresolvedSourceMaps.length ? { unresolvedSourceMaps } : {}),
    monitoredMs: observed.summary.actualMonitorMs,
    elapsedMs: Date.now() - started,
    clean: !errors.length && !failedRequests.length,
    counts,
    errors,
    warnings,
    failedRequests,
    // Logged before this check began (replayed by Chrome on a reused tab): evidence, not counted.
    ...(beforeWindow.length ? { beforeWindow } : {}),
    ...(webmcpTools.length ? { webmcpTools } : {}),
    screenshot: tiles[0] ?? null,
    artifacts: {
      screenshots: tiles,
      har: observed.harPath,
      events: observed.eventsPath,
      networkSummary: observed.summaryPath,
    },
  });
  // The check's verdict and counts, once, as dev-check.json holds them (the monitor's metric line
  // leaves settled and the unanswered count to this check, which completes them after it).
  process.stdout.write(
    `[METRIC] dev-check waitUntil=${waitUntil} settled=${settled} ${Object.entries(
      counts
    )
      .map(([name, value]) => `${name}=${value}`)
      .join(' ')}\n`
  );
  if (unresolvedSourceMaps.length)
    process.stdout.write(
      `[FINDING] SOURCEMAP_UNRESOLVED count=${unresolvedSourceMaps.length} reason=DEV_TIMEOUT_MS reached before these maps loaded; their stacks keep generated positions scripts=${unresolvedSourceMaps.join(' ')}\n`
    );
  if (setupUnfinished)
    process.stdout.write(
      `[FINDING] DEV_CHECK_SETUP_UNFINISHED ${setupUnfinished}\n`
    );
  if (screenshotSkipped)
    process.stdout.write(
      `[FINDING] DEV_CHECK_SCREENSHOT_SKIPPED ${screenshotSkipped}\n`
    );
  if (pageNotRead)
    process.stdout.write(`[FINDING] DEV_CHECK_PAGE_NOT_READ ${pageNotRead}\n`);
  process.stdout.write(`[ARTIFACT] DEV_CHECK ${saved.file}\n`);
  if (webmcpTools.length > 0) {
    process.stdout.write(
      `${formatWebMcpLine(webmcpTools, '[NOTE] WebMCP tools on page')}\n`
    );
  }
}
