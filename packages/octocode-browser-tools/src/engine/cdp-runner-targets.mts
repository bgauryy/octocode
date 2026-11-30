// Which Chrome target a runner attaches to: the DevTools HTTP endpoint, target selection by
// flag (browser, new tab, id, URL, type, first page), the target inventory and the first navigation.
import { join } from 'path';
import type { Session } from './cdp-connection.mjs';
import type { CdpProtocolSchema } from './cdp-types.mjs';
import type { StealthSession } from './stealth-session.mjs';
import { cdpHttp, cdpRequest } from './engine-io.mjs';
import { errorMessage } from './error-message.mjs';
import {
  applyMandatoryStealth,
  isAboutOrDataUrl,
  stealthEnabled,
} from './mandatory-stealth.mjs';
import {
  readJsonObject,
  writeJson,
  writeTargetSnapshot,
} from './cdp-runner-session.mjs';
import { pageOwner } from './target-owner.mjs';
import { readSessionMeta, updateSessionMeta } from './session-meta.mjs';
import { DEFAULT_PORT } from './session-registry.mjs';
import { navigationEvents } from './navigation-events.mjs';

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

function uniqueTarget(
  matches: ChromeTarget[],
  strict: boolean | undefined
): ChromeTarget | undefined {
  if (strict && matches.length > 1)
    throw new Error(
      `Ambiguous target: ${matches.length} matches. Run tabs and pass connection.target (--target <id>).`
    );
  return matches[0];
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
  const pool = sel.targetType
    ? targets.filter(t => t.type === sel.targetType)
    : targets;
  const t = uniqueTarget(
    pool.filter(x => x.url && x.url.includes(targetUrl)),
    sel.strict
  );
  if (!t) {
    const available = targets.map(x => `  [${x.type}] ${x.url}`).join('\n');
    return {
      error: `[CDP_RUNNER] No target URL matching "${targetUrl}". Available targets:\n${available}`,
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
    strict
  );
  if (!t) {
    const available = [...new Set<string>(targets.map(x => x.type))].join(', ');
    return {
      error: `[CDP_RUNNER] No target of type "${targetType}". Available types: ${available}`,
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
  const pages = (await chrome.targets()).filter(
    t => t.type === 'page' && t.subtype !== 'prerender'
  );
  const selected = pages.find(t => t.id === sel.preferredId);
  if (selected) {
    note(`[CDP_RUNNER] Using the tab open selected: ${selected.url}`);
    return attach(selected);
  }
  if (sel.browserFallback && pages.length !== 1) {
    note(
      `[CDP_RUNNER] ${pages.length} tabs and none selected: using the browser target`
    );
    const browser = await browserTarget(chrome, {});
    browser.targetInfo.ambiguousPages = pages.length;
    return browser;
  }
  const t = uniqueTarget(pages, sel.strict);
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
 * { error } to print before exiting. An ambiguous match under sel.strict throws.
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

async function loadOrTimeout(cdp: Session, url: string, log: Log) {
  await cdp.send('Page.setLifecycleEventsEnabled', { enabled: true });
  const events = navigationEvents(cdp, 'load');
  try {
    const navigation = await cdp.send('Page.navigate', { url });
    if (navigation.errorText)
      throw new Error(`Navigation failed: ${navigation.errorText}`);
    const completed = await events.wait(navigation, 15000);
    if (!completed)
      log(
        '[FINDING] PAGE_LOAD_TIMEOUT load event not observed within 15000ms; page may still be rendering'
      );
  } finally {
    events.dispose();
  }
}

/** Navigates the attached tab and waits up to 15s for load; returns the URL it reached. */
export async function navigateTab(
  cdp: Session,
  url: string,
  log: Log
): Promise<string> {
  await cdp.send('Page.enable');
  await loadOrTimeout(cdp, url, log);
  const location = await cdp.send('Runtime.evaluate', {
    expression: 'location.href',
    returnByValue: true,
  });
  return typeof location.result?.value === 'string' && location.result.value
    ? location.result.value
    : url;
}

/**
 * Loads the URL a new tab was opened without: stealth setup first when enabled, so the first
 * document load already runs under the overrides, then the navigation. Returns the URL reached.
 */
export async function stealthThenNavigate(
  cdp: StealthSession,
  pendingNavigate: string | null,
  { log, note }: { log: Log; note: Log }
): Promise<string | undefined> {
  if (stealthEnabled())
    await applyMandatoryStealth(cdp, {
      navigateUrl: pendingNavigate ?? undefined,
    });
  if (!pendingNavigate) return undefined;
  note(`[CDP_RUNNER] Navigating to ${pendingNavigate}`);
  return navigateTab(cdp, pendingNavigate, log);
}

// A tab opened on about: or data: is usable once its document has loaded.
export async function confirmTabLoaded(cdp: Session, note: Log) {
  await cdp
    .send(
      'Runtime.evaluate',
      {
        expression:
          "document.readyState === 'complete' || new Promise(resolve => addEventListener('load', resolve, { once: true }))",
        awaitPromise: true,
      },
      undefined,
      { timeoutMs: 15000 }
    )
    .catch((error: unknown) =>
      note(`[CDP_RUNNER] New tab load not confirmed: ${errorMessage(error)}`)
    );
}
