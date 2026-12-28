// Which Chrome target a runner attaches to: the DevTools HTTP endpoint, target selection by
// flag (browser, new tab, id, URL, type, first page), the target inventory and the first navigation.
import { join } from 'path';
import type { Session } from './cdp-connection.mjs';
import type {
  CdpEvaluateResult,
  CdpMethodReturns,
  CdpProtocolSchema,
} from './cdp-types.mjs';
import type { StealthSession } from './stealth-session.mjs';
import { cdpHttp, cdpRequest } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';
import { browserSwapRefusal } from './cdp-runner-guard.mjs';
import {
  applyMandatoryStealth,
  isAboutOrDataUrl,
  stealthEnabled,
} from './mandatory-stealth.mjs';
import {
  TARGET_AMBIGUOUS,
  TARGET_CANDIDATE,
  TARGET_NOT_FOUND,
  readJsonObject,
  writeJson,
  writeTargetSnapshot,
} from './cdp-runner-session.mjs';
import { pageOwner } from './target-owner.mjs';
import {
  originAndPath,
  readSessionMeta,
  updateSessionMeta,
} from './session-meta.mjs';
import { DEFAULT_PORT } from './session-registry.mjs';
import { navigationEvents } from './navigation-events.mjs';
import {
  answerBy,
  noteSpentBeforeCapture,
  runStart,
} from './cdp-checks/live-har-wait.mjs';

/** A /json target row; the runner attaches to its webSocketDebuggerUrl. */
type ChromeTarget = {
  id: string;
  type: string;
  subtype?: string;
  url: string;
  title: string;
  webSocketDebuggerUrl?: string;
  /** On a browser fallback: how many tabs were open with none chosen. */
  ambiguousPages?: number;
};

/** The selected target, or the message to print before exiting. */
type Selection =
  | { error: string }
  | {
      error?: undefined;
      targetWsUrl?: string;
      targetInfo: ChromeTarget;
      openedTabId?: string;
      pendingNavigate?: string | null;
    };

/** The --browser, --new-tab, --target, --target-url, --target-type and --strict-target flags. */
type TargetFlags = {
  browser?: boolean;
  /** Raw cdp without a page selector: attach the browser when no single tab is chosen. */
  browserFallback?: boolean;
  newTab?: string;
  targetId?: string;
  targetUrl?: string;
  targetType?: string;
  strict?: boolean;
  /** The tab `open --url` selected: the default page while it exists. */
  preferredId?: string;
  /** A tab group made with the `group` command on `port`, and the zero-based tab within it. */
  group?: string;
  groupIndex?: number;
  port?: string;
};

/** A CDP Target.TargetInfo row from Target.getTargets. */
type CdpTargetInfo = { targetId: string; type: string; parentId?: string };

type Log = (line: string) => void;

/** Chrome's DevTools HTTP endpoint on one port. */
export function chromeEndpoint(port: string) {
  return {
    version: (): Promise<{ Browser: string; webSocketDebuggerUrl: string }> =>
      cdpHttp(port, '/json/version'),
    targets: (): Promise<ChromeTarget[]> => cdpHttp(port, '/json'),
    open: (url: string): Promise<ChromeTarget> =>
      cdpHttp(port, `/json/new?${encodeURIComponent(url)}`, { method: 'PUT' }),
    // Chrome answers /json/activate with the plain text `Target activated` (labelled JSON), so only the status counts.
    activate: async (id: string) => {
      await cdpRequest(port, `/json/activate/${id}`);
    },
    close: async (id: string) => {
      try {
        await cdpRequest(port, `/json/close/${id}`, { timeoutMs: 3000 });
        return true;
      } catch {
        return false;
      }
    },
    protocol: (): Promise<CdpProtocolSchema> => cdpHttp(port, '/json/protocol'),
  };
}

type ChromeEndpoint = ReturnType<typeof chromeEndpoint>;

/** One candidate row per target (id, type, title, query-stripped URL); the adapter turns each into an executable call. */
const candidateRows = (targets: ChromeTarget[]) =>
  targets.map(
    t =>
      `${TARGET_CANDIDATE} ${JSON.stringify({ id: t.id, type: t.type, title: t.title, url: originAndPath(t.url) })}`
  );

/** The reply to an ambiguous selection: one coded line naming the count, then one candidate row per match. */
export function ambiguousTargets(matches: ChromeTarget[], what: string) {
  return [
    `${TARGET_AMBIGUOUS} Ambiguous target: ${matches.length} ${what}; pass connection.target (--target <id>) with one candidate id.`,
    ...candidateRows(matches),
  ].join('\n');
}

/** The single match, or the first under a non-strict selection; an ambiguous strict one throws the candidates. */
function uniqueTarget(
  matches: ChromeTarget[],
  strict: boolean | undefined,
  what: string
): ChromeTarget | undefined {
  if (strict && matches.length > 1)
    throw new Error(ambiguousTargets(matches, what));
  return matches[0];
}

/**
 * Chrome's own pages (new tab page, settings, extension pages): opening them needs consent, so they
 * are never a task tab by default. They are still chosen by id, by URL, or when no other page exists.
 */
export const isInternalPage = (t: ChromeTarget) =>
  /^(chrome|chrome-untrusted|chrome-search|chrome-extension|devtools):/i.test(
    t.url
  );

/** Live page targets (no prerender); a web page wins over Chrome's own pages when both exist. */
function taskPages(targets: ChromeTarget[]) {
  const pages = targets.filter(
    t => t.type === 'page' && t.subtype !== 'prerender'
  );
  const web = pages.filter(t => !isInternalPage(t));
  return web.length ? web : pages;
}

const attach = (t: ChromeTarget): Selection => ({
  targetWsUrl: t.webSocketDebuggerUrl,
  targetInfo: t,
});

async function browserTarget(
  chrome: ChromeEndpoint,
  sel: TargetFlags
): Promise<Extract<Selection, { error?: undefined }>> {
  const pageSelection =
    sel.newTab || sel.targetId || sel.targetUrl || sel.targetType;
  if (pageSelection || stealthEnabled())
    throw new Error(
      '--browser cannot combine with page selection or --stealth'
    );
  const version = await chrome.version();
  return {
    targetWsUrl: version.webSocketDebuggerUrl,
    targetInfo: {
      id: 'browser',
      type: 'browser',
      title: version.Browser,
      url: '',
    },
  };
}

// A non-blank URL opens on about:blank first and navigates after stealth is applied.
export async function newTabTarget(
  chrome: ChromeEndpoint,
  tabUrl: string,
  note: Log
): Promise<Extract<Selection, { error?: undefined }>> {
  const openUrl = !isAboutOrDataUrl(tabUrl) ? 'about:blank' : tabUrl;
  const pendingNavigate = openUrl !== tabUrl ? tabUrl : null;
  const tab = await chrome.open(openUrl);
  note(
    `[CDP_RUNNER] Opened new tab (${tab.id}) -> ${openUrl}${pendingNavigate ? ` (pending ${pendingNavigate})` : ''}`
  );
  return {
    targetWsUrl: tab.webSocketDebuggerUrl,
    targetInfo: { id: tab.id, url: tab.url, title: tab.title, type: tab.type },
    openedTabId: tab.id,
    pendingNavigate,
  };
}

async function targetById(
  chrome: ChromeEndpoint,
  id: string
): Promise<Selection> {
  const t = (await chrome.targets()).find(x => x.id === id);
  if (!t) return { error: `[CDP_RUNNER] Target ${id} not found` };
  await chrome.activate(id).catch(() => {});
  return attach(t);
}

/** The n-th tab of a group, selected exactly like --target <id>; an unknown group, index or closed tab lists the group. */
async function targetByGroup(
  chrome: ChromeEndpoint,
  sel: TargetFlags & { group: string }
): Promise<Selection> {
  const port = sel.port ?? DEFAULT_PORT;
  const groups = readSessionMeta(port).groups ?? {};
  const ids = groups[sel.group];
  if (!ids) {
    const known = Object.keys(groups);
    return {
      error: `[CDP_RUNNER] Unknown group "${sel.group}" on port ${port}. Groups: ${known.length ? known.join(', ') : '(none; group open creates one)'}`,
    };
  }
  const live = await chrome.targets();
  const tabs = ids
    .map(
      (id, index) =>
        `  [${index}] ${id} ${live.find(t => t.id === id)?.url ?? '(closed)'}`
    )
    .join('\n');
  const index = sel.groupIndex ?? 0;
  if (index >= ids.length)
    return {
      error: `[CDP_RUNNER] Group "${sel.group}" has ${ids.length} tab${ids.length === 1 ? '' : 's'}; index ${index} is out of range. Tabs:\n${tabs}`,
    };
  if (!live.some(t => t.id === ids[index]))
    return {
      error: `[CDP_RUNNER] Tab ${ids[index]} (group "${sel.group}" index ${index}) is closed. Current tabs:\n${tabs}`,
    };
  return targetById(chrome, ids[index]);
}

async function targetByUrl(
  chrome: ChromeEndpoint,
  sel: TargetFlags,
  targetUrl: string,
  note: Log
): Promise<Selection> {
  const targets = (await chrome.targets()).filter(
    t => t.subtype !== 'prerender'
  );
  // A URL picks a tab: a worker or frame sharing the page's URL never competes with it. Another
  // type is chosen by URL only when no page matches, or when --target-type names it.
  const matching = targets.filter(x => x.url && x.url.includes(targetUrl));
  const pages = matching.filter(x => x.type === 'page');
  const [pool, what] = sel.targetType
    ? [
        matching.filter(x => x.type === sel.targetType),
        `${sel.targetType} targets`,
      ]
    : pages.length
      ? [pages, 'page targets']
      : [matching, 'targets'];
  const t = uniqueTarget(pool, sel.strict, `${what} match "${targetUrl}"`);
  if (!t) {
    // The tabs this selection could pick instead: with --target-type its targets, else the task
    // pages a selection without a URL chooses from (no frame, worker or browser_ui target).
    const candidates = sel.targetType
      ? targets.filter(x => x.type === sel.targetType)
      : taskPages(targets);
    return {
      error: [
        `${TARGET_NOT_FOUND} No target URL matching "${targetUrl}"${sel.targetType ? ` among ${sel.targetType} targets` : ''}; ${candidates.length} candidate${candidates.length === 1 ? '' : 's'}: pass connection.target (--target <id>) with one candidate id, or a targetUrl one of them contains.`,
        ...candidateRows(candidates),
      ].join('\n'),
    };
  }
  note(`[CDP_RUNNER] Matched target [${t.type}]: ${t.url}`);
  return attach(t);
}

async function targetByType(
  chrome: ChromeEndpoint,
  targetType: string,
  strict: boolean | undefined,
  note: Log
): Promise<Selection> {
  const targets = await chrome.targets();
  const t = uniqueTarget(
    targets.filter(x => x.type === targetType),
    strict,
    `targets of type "${targetType}"`
  );
  if (!t) {
    const available = [...new Set<string>(targets.map(x => x.type))].join(', ');
    return {
      error: `${TARGET_NOT_FOUND} No target of type "${targetType}". Available types: ${available}`,
    };
  }
  note(`[CDP_RUNNER] Matched target [${t.type}]: ${t.url}`);
  return attach(t);
}

async function firstPage(
  chrome: ChromeEndpoint,
  sel: TargetFlags,
  note: Log
): Promise<Selection> {
  const targets = await chrome.targets();
  const selected = targets.find(
    t =>
      t.id === sel.preferredId && t.type === 'page' && t.subtype !== 'prerender'
  );
  if (selected) {
    note(`[CDP_RUNNER] Using the tab open selected: ${selected.url}`);
    return attach(selected);
  }
  const pages = taskPages(targets);
  if (sel.browserFallback && pages.length !== 1) {
    note(
      `[CDP_RUNNER] ${pages.length} tabs and none selected: using the browser target`
    );
    const browser = await browserTarget(chrome, {});
    browser.targetInfo.ambiguousPages = pages.length;
    return browser;
  }
  const t = uniqueTarget(pages, sel.strict, 'page targets and none selected');
  // No match means no page at all: uniqueTarget only returns undefined for an empty list.
  if (!t)
    return {
      error:
        '[CDP_RUNNER] No page targets. Open a tab in Chrome first, or use --new-tab <url>',
    };
  note(`[CDP_RUNNER] Using tab: ${t.url}`);
  return attach(t);
}

/**
 * The target to attach to: { targetWsUrl, targetInfo, openedTabId?, pendingNavigate? }, or
 * { error } to print before exiting. An ambiguous match under sel.strict throws its candidates.
 * Page-targeted selection prefers page targets: with no selector only pages count, and a URL
 * picks among matching pages before any worker or frame (chosen by URL only when no page matches,
 * or by --target-type or id).
 */
export async function selectTarget(
  chrome: ChromeEndpoint,
  sel: TargetFlags,
  note: Log
): Promise<Selection> {
  const port = sel.port ?? DEFAULT_PORT;
  const meta = readSessionMeta(port);
  if (meta.defaultBrowser && sel.group && sel.group !== 'Octocode🐙') {
    return {
      error: `[CDP_RUNNER] Port ${port} is connected to your default browser: only the "Octocode🐙" group is permitted.`,
    };
  }
  if (meta.defaultBrowser && sel.newTab) {
    const opened = await newTabTarget(chrome, sel.newTab, note);
    if (opened.openedTabId) {
      try {
        const latest = readSessionMeta(port);
        const existingIds = latest.groups?.['Octocode🐙'] ?? [];
        if (!existingIds.includes(opened.openedTabId)) {
          updateSessionMeta(port, {
            groups: {
              ...latest.groups,
              'Octocode🐙': [...existingIds, opened.openedTabId],
            },
          });
        }
      } catch {
        // Read-only sandbox keeps in-memory selection.
      }
    }
    return opened;
  }
  if (sel.browser) return browserTarget(chrome, sel);
  if (sel.newTab) return newTabTarget(chrome, sel.newTab, note);
  if (sel.targetId) return targetById(chrome, sel.targetId);
  if (sel.group) return targetByGroup(chrome, { ...sel, group: sel.group });
  if (sel.targetUrl) return targetByUrl(chrome, sel, sel.targetUrl, note);
  if (meta.defaultBrowser) {
    return targetByGroup(chrome, { ...sel, group: 'Octocode🐙' });
  }
  if (sel.targetType)
    return targetByType(chrome, sel.targetType, sel.strict, note);
  return firstPage(chrome, sel, note);
}

/**
 * The target selection with its notes held back. Selection reads the browser's tabs, and the port
 * may change hands after the runner's identity probe: the caller prints the notes (or the
 * selection error) only once `confirmBrowser` passed, so a swapped browser's tab URLs never print.
 * A thrown selection (an ambiguous match) becomes its error text.
 */
export async function heldSelection(chrome: ChromeEndpoint, sel: TargetFlags) {
  const notes: string[] = [];
  const selected: Selection = await selectTarget(chrome, sel, line =>
    notes.push(line)
  ).catch((error: unknown) => {
    const message = errorMessage(error);
    return {
      error: message.startsWith('[') ? message : `[CDP_RUNNER] ${message}`,
    };
  });
  return { selected, notes };
}

/**
 * Refusal when the browser answering on `port` now is not the launch the consent check approved
 * (see browserSwapRefusal); undefined when it is, or when no check ran.
 */
export async function confirmBrowser(
  chrome: ChromeEndpoint,
  port: string,
  approved: string | undefined
) {
  if (!approved) return undefined;
  const version = await chrome.version().catch(() => null);
  return browserSwapRefusal(port, approved, version?.webSocketDebuggerUrl);
}

/** How the target was selected, as recorded in the session metadata. */
export function selectionVia(sel: TargetFlags) {
  if (sel.newTab) return 'new-tab';
  if (sel.targetId) return 'target';
  if (sel.group) return 'group';
  if (sel.targetUrl) return 'target-url';
  if (sel.targetType) return 'target-type';
  return 'first-page';
}

function targetsContinuation(file: string, count: number) {
  return {
    count,
    artifact: file,
    next: {
      continue: {
        command: process.execPath,
        args: [join(import.meta.dirname, 'evidence-query.mjs'), '--file', file],
      },
    },
  };
}

/**
 * cdp.foreground(): brings the attached page to the front. An iframe target activates its
 * top-level page owner through a short-lived browser session.
 */
export function attachForeground<T extends Session>(
  cdp: T,
  targetInfo: ChromeTarget,
  browserSession: () => Promise<Session>
): T & { foreground(): Promise<unknown> } {
  const foreground = async () => {
    if (targetInfo.type !== 'iframe') return cdp.send('Page.bringToFront');
    const browser = await browserSession();
    try {
      const targetInfos: CdpTargetInfo[] = (
        await browser.send('Target.getTargets')
      ).targetInfos;
      const owner = pageOwner(
        targetInfos,
        targetInfos.find(info => info.targetId === targetInfo.id)
      );
      if (!owner)
        throw new Error(
          'Cannot resolve iframe parent page from Target.getTargets parentId'
        );
      await browser.send('Target.activateTarget', { targetId: owner.targetId });
    } finally {
      browser.close();
    }
    return undefined;
  };
  return Object.assign(cdp, { foreground });
}

/** Records and prints the target inventory; a large one is written to a file with a query continuation. */
export async function listTargets(
  chrome: ChromeEndpoint,
  {
    port,
    browser,
    session,
  }: {
    port: string;
    browser: string;
    session: {
      sessionMetaDir: string;
      sessionMetaFile: string;
      targetSnapshotFile: string;
    };
  },
  log: Log
) {
  const nowIso = new Date().toISOString();
  const targets = await chrome.targets();
  writeTargetSnapshot(session.targetSnapshotFile, {
    capturedAt: nowIso,
    port,
    targets,
  });
  writeJson(session.sessionMetaFile, {
    ...readJsonObject(session.sessionMetaFile),
    port,
    browser,
    lastListedTargetsAt: nowIso,
    updatedAt: nowIso,
  });
  const groupMeta = readSessionMeta(port);
  const groups = Object.entries(groupMeta.groups ?? {});
  // Chrome's own UI and extension backgrounds are never task targets; tabs and site workers stay,
  // and the target snapshot keeps every row.
  const rows = targets
    .filter(
      t => t.type === 'page' || !/^(chrome|chrome-extension):/.test(t.url)
    )
    .map(t => {
      const member = groups.flatMap(([name, ids]) =>
        ids.includes(t.id)
          ? [
              {
                group: name,
                groupIndex: ids.indexOf(t.id),
                private: Boolean(groupMeta.contexts?.[name]),
              },
            ]
          : []
      )[0];
      return {
        id: t.id,
        type: t.type,
        url: t.url,
        title: t.title,
        ...member,
      };
    });
  const encoded = JSON.stringify(rows, null, 2);
  // Small inventories stay convenient; large ones retain an immutable source
  // and a lossless query continuation instead of overflowing agent context.
  if (Buffer.byteLength(encoded) <= 18000) {
    log(encoded);
    return;
  }
  const file = join(
    session.sessionMetaDir,
    `targets-${Date.now()}-${Math.random().toString(36).slice(2)}.json`
  );
  writeJson(file, rows);
  log(JSON.stringify(targetsContinuation(file, rows.length)));
}

/** The longest wait for the load of a URL the runner navigates a new tab to (within any bound). */
const NEW_TAB_LOAD_MS = 15000;

/**
 * One call of the runner's own work on a tab it opened, answered no later than `deadline` (the
 * run's readiness bound: the recipe's bound from the run's start; none: as long as the connection
 * waits). Undefined when no answer came by then: `report` names the call (`code`), the time it had,
 * the bound by name and what is not confirmed, the session records it as what spent that bound
 * (`purpose`), and the run goes on. The capture's own bound is not this one when the recipe has a
 * window: it adds the window, so the capture may still have time (its rows say how much).
 */
async function boundedCall(
  cdp: Session,
  deadline: number | undefined,
  method: string,
  params: object,
  {
    code,
    missing,
    purpose,
    report,
  }: { code: string; missing: string; purpose: string; report: Log }
) {
  const sentAt = Date.now();
  const reply = await answerBy(cdp, deadline, method, params);
  if (reply.answered) return reply.result;
  noteSpentBeforeCapture(cdp, method, purpose);
  // Only a deadline leaves a call without its answer (answerBy waits as long as the connection
  // without one): the run's readiness bound, counted from the run's start.
  const readiness = `the run's readiness bound (${deadline! - runStart(cdp)} ms from the run's start)`;
  report(
    `[FINDING] ${code} method=${method} waitedMs=${Date.now() - sentAt} reason=${reply.waitedMs ? `no answer within ${readiness}` : `not sent: ${readiness} was spent before it`}: ${missing}, and the run went on (the capture's bound adds the recipe's window, if any, to it)`
  );
  return undefined;
}

/** Why a navigation of a new tab is not confirmed when one of its calls gets no answer in time. */
const navigationUnconfirmed = (url: string, log: Log) => ({
  code: 'NEW_TAB_NAVIGATION_UNCONFIRMED',
  missing: `the new tab was not confirmed navigated to ${url}`,
  purpose: "the new tab's navigation",
  report: log,
});

/** Navigates the tab and waits for its load; undefined when a call got no answer by `deadline`. */
async function loadOrTimeout(
  cdp: Session,
  url: string,
  log: Log,
  deadline: number | undefined
) {
  const unconfirmed = navigationUnconfirmed(url, log);
  if (
    !(await boundedCall(
      cdp,
      deadline,
      'Page.setLifecycleEventsEnabled',
      { enabled: true },
      unconfirmed
    ))
  )
    return undefined;
  const events = navigationEvents(cdp, 'load');
  try {
    const navigation = (await boundedCall(
      cdp,
      deadline,
      'Page.navigate',
      { url },
      unconfirmed
    )) as CdpMethodReturns['Page.navigate'] | undefined;
    if (!navigation) return undefined;
    if (navigation.errorText)
      throw new Error(`Navigation failed: ${navigation.errorText}`);
    // Within the run's readiness bound, when it has one.
    const loadMs =
      deadline === undefined
        ? NEW_TAB_LOAD_MS
        : Math.max(0, Math.min(NEW_TAB_LOAD_MS, deadline - Date.now()));
    const completed = await events.wait(navigation, loadMs);
    if (!completed)
      log(
        `[FINDING] PAGE_LOAD_TIMEOUT load event not observed within ${loadMs}ms${loadMs < NEW_TAB_LOAD_MS ? " (the run's readiness bound)" : ''}; page may still be rendering`
      );
    return navigation;
  } finally {
    events.dispose();
  }
}

/**
 * Navigates the attached tab and waits up to 15 s, never past `deadline` (the run's readiness
 * bound), for its load; returns the URL it reached, or undefined when a call got no answer by
 * `deadline` (the reply names it).
 */
export async function navigateTab(
  cdp: Session,
  url: string,
  log: Log,
  deadline?: number
): Promise<string | undefined> {
  const unconfirmed = navigationUnconfirmed(url, log);
  if (!(await boundedCall(cdp, deadline, 'Page.enable', {}, unconfirmed)))
    return undefined;
  if (!(await loadOrTimeout(cdp, url, log, deadline))) return undefined;
  const location = await boundedCall(
    cdp,
    deadline,
    'Runtime.evaluate',
    { expression: 'location.href', returnByValue: true },
    unconfirmed
  );
  if (!location) return undefined;
  const { result } = location as CdpEvaluateResult;
  return typeof result?.value === 'string' && result.value ? result.value : url;
}

/**
 * Loads the URL a new tab was opened without: stealth setup first when enabled, so the first
 * document load already runs under the overrides, then the navigation, which waits no later than
 * `deadline` (the run's readiness bound). Returns the URL reached; undefined when none was
 * confirmed.
 */
export async function stealthThenNavigate(
  cdp: StealthSession,
  pendingNavigate: string | null,
  { log, note, deadline }: { log: Log; note: Log; deadline?: number }
): Promise<string | undefined> {
  if (stealthEnabled())
    await applyMandatoryStealth(cdp, {
      navigateUrl: pendingNavigate ?? undefined,
    });
  if (!pendingNavigate) return undefined;
  note(`[CDP_RUNNER] Navigating to ${pendingNavigate}`);
  return navigateTab(cdp, pendingNavigate, log, deadline);
}

/**
 * A tab opened on about: or data: is usable once its document has loaded. The check waits no
 * later than `deadline`, the run's readiness bound when its recipe sets one (a capture's
 * *_TIMEOUT_MS, counted from this check), else as long as the connection waits for any answer (the
 * runner's --timeout). When no answer came by then, or it failed, `report` gets one finding naming
 * the call and the time it had, and the run goes on.
 */
export async function confirmTabLoaded(
  cdp: Session,
  report: Log,
  deadline?: number
) {
  const sentAt = Date.now();
  await boundedCall(
    cdp,
    deadline,
    'Runtime.evaluate',
    {
      expression:
        "document.readyState === 'complete' || new Promise(resolve => addEventListener('load', resolve, { once: true }))",
      awaitPromise: true,
    },
    {
      code: 'NEW_TAB_LOAD_UNCONFIRMED',
      missing: "the new tab's document was not confirmed loaded",
      purpose: "the new tab's readiness check",
      report,
    }
  ).catch((error: unknown) =>
    report(
      `[FINDING] NEW_TAB_LOAD_UNCONFIRMED method=Runtime.evaluate waitedMs=${Date.now() - sentAt} reason=${errorMessage(error)}: the new tab's document was not confirmed loaded, and the run went on`
    )
  );
}

/**
 * The reply's note for a tab this call opened and kept open (the default, keepTab): which tab it
 * is and how to reach or close it.
 */
export const keptTabNote = (id: string) =>
  `[NOTE] new tab ${id} kept open (keepTab, the default): reach it with connection.target "${id}"; connection.closeTab: true closes the tab a call opens when the call ends`;
