// Visual Chrome Tab Group synchronization (`chrome.tabGroups`) for isolated Chrome sessions.
// Loads a tiny ephemeral unpacked MV3 helper via `Extensions.loadUnpacked`, maps exact CDP
// `targetId`s to `chrome.tabs` integer IDs via `chrome.debugger.getTargets()`, groups/updates
// the tab strip pill (default `'Octocode🐙'` in purple), and immediately uninstalls the helper
// so zero extension targets or service workers remain while the Chrome Tab Group persists.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { connectCDP } from './cdp-connection.mjs';
import { chromeEndpoint } from './cdp-runner-targets.mjs';

export const DEFAULT_OCTOCODE_GROUP = 'Octocode🐙';

/**
 * Valid group names: 1–64 chars starting with a letter, digit, or emoji, containing letters,
 * digits, emojis, `.`, `_`, `-`, or single internal spaces (e.g. `'🐙 octocode'`, `'alpha'`).
 */
export const GROUP_NAME_PATTERN =
  /^(?:[\p{L}\p{N}\p{Extended_Pictographic}])(?:[\p{L}\p{N}\p{Extended_Pictographic}._-]|\uFE0F|\u200D| (?=[\p{L}\p{N}\p{Extended_Pictographic}])){0,63}$/u;

export type VisualTabGroupInfo = {
  grouped: number;
  groupId?: number;
  title: string;
  color: string;
};

const HELPER_MANIFEST = JSON.stringify(
  {
    manifest_version: 3,
    name: 'Octocode Tab Groups Helper',
    version: '1.0.0',
    permissions: ['tabs', 'tabGroups', 'debugger'],
    background: { service_worker: 'sw.js' },
  },
  null,
  2
);

const HELPER_SW = `globalThis.octoSyncTabGroup = async (targetIds, title, color) => {
  const wanted = new Set(targetIds);
  for (let poll = 0; poll < 18; poll++) {
    try {
      const targets = await chrome.debugger.getTargets();
      const matched = targets.filter(t => wanted.has(t.id) && typeof t.tabId === 'number');
      const tabIds = [];
      let windowId;
      for (const item of matched) {
        try {
          const tab = await chrome.tabs.get(item.tabId);
          if (windowId === undefined) windowId = tab.windowId;
          if (tab.windowId === windowId) tabIds.push(item.tabId);
        } catch {}
      }
      if (tabIds.length && (tabIds.length >= wanted.size || poll >= 14)) {
        const existing = await chrome.tabGroups.query(windowId !== undefined ? { title, windowId } : { title });
        const groupId = existing[0]?.id !== undefined
          ? await chrome.tabs.group({ groupId: existing[0].id, tabIds })
          : await chrome.tabs.group({ tabIds });
        const updated = await chrome.tabGroups.update(groupId, { title, color, collapsed: false });
        return { grouped: tabIds.length, groupId, title: updated.title ?? title, color: updated.color ?? color };
      }
    } catch {}
    await new Promise(r => setTimeout(r, 120));
  }
  return { grouped: 0, title, color };
};
`;

function ensureHelperDir(stateDir: string): string {
  const dir = join(stateDir, 'tab-group-helper');
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  writeFileSync(join(dir, 'manifest.json'), HELPER_MANIFEST, { mode: 0o600 });
  writeFileSync(join(dir, 'sw.js'), HELPER_SW, { mode: 0o600 });
  return dir;
}

export function visualGroupColorFor(_title: string): string {
  return 'purple';
}

/**
 * Best-effort visual tab grouping in Chrome's tab bar. Returns metadata when Chrome grouped
 * at least one tab visually, or `null` when the browser does not allow unpacked helper loading
 * (for example, an attached external Chrome launched without `--enable-unsafe-extension-debugging`).
 */
export async function syncVisualTabGroup(
  port: string | number,
  targetIds: readonly string[],
  title: string,
  stateDir: string
): Promise<VisualTabGroupInfo | null> {
  if (!targetIds.length) return null;
  let extDir: string;
  try {
    extDir = ensureHelperDir(stateDir);
  } catch {
    return null;
  }
  const color = visualGroupColorFor(title);
  let cdp: Awaited<ReturnType<typeof connectCDP>> | null = null;
  let extId: string | undefined;
  try {
    const version = await chromeEndpoint(String(port)).version();
    if (!version.webSocketDebuggerUrl) return null;
    cdp = await connectCDP(version.webSocketDebuggerUrl, {
      targetInfo: { type: 'browser' },
      timeoutMs: 5000,
    });
    // 1. Fast path for Octocode defaultBrowser bridge (Extension `chrome.tabGroups` or macOS named window group).
    try {
      const bridged = (await cdp.send('Octocode.groupTabs', {
        targetIds: [...targetIds],
        title,
        color,
      })) as VisualTabGroupInfo | undefined;
      if (
        bridged &&
        typeof bridged.grouped === 'number' &&
        bridged.grouped > 0
      ) {
        return bridged;
      }
    } catch {
      // Not an Octocode bridge or extension not loaded; fall through to unpacked helper on isolated Chrome.
    }
    for (let loadTry = 0; loadTry < 16; loadTry++) {
      try {
        const loaded = await cdp.send('Extensions.loadUnpacked', {
          path: resolve(extDir),
        });
        extId = typeof loaded?.id === 'string' ? loaded.id : undefined;
        if (extId) break;
      } catch (err) {
        const msg = err instanceof Error ? err.message : '';
        // Dock-launched personal Chrome lacks `--enable-unsafe-extension-debugging`: fail fast instead of polling 2.4s.
        if (
          /not available|not allowed|disabled|wasn't found|unknown method/i.test(
            msg
          )
        ) {
          return null;
        }
        // Otherwise ExtensionRegistrar may still be initializing during visible cold launch.
      }
      await new Promise(r => setTimeout(r, 150));
    }
    if (!extId) return null;

    for (let attempt = 0; attempt < 40; attempt++) {
      const { targetInfos } = await cdp.send('Target.getTargets', {});
      const sw = (
        targetInfos as { type?: string; targetId?: string; url?: string }[]
      ).find(
        t =>
          t.type === 'service_worker' &&
          typeof t.url === 'string' &&
          t.url.includes(extId!)
      );
      if (sw?.targetId) {
        try {
          const { sessionId } = await cdp.send('Target.attachToTarget', {
            targetId: sw.targetId,
            flatten: true,
          });
          const evaluated = await cdp.send(
            'Runtime.evaluate',
            {
              expression: `typeof globalThis.octoSyncTabGroup === 'function' ? globalThis.octoSyncTabGroup(${JSON.stringify([...targetIds])}, ${JSON.stringify(title)}, ${JSON.stringify(color)}) : 'PENDING_SW'`,
              awaitPromise: true,
              returnByValue: true,
            },
            sessionId
          );
          if (evaluated?.result?.value === 'PENDING_SW') {
            await new Promise(r => setTimeout(r, 125));
            continue;
          }
          const value = evaluated?.result?.value as
            VisualTabGroupInfo | undefined;
          return value && typeof value.grouped === 'number' && value.grouped > 0
            ? value
            : null;
        } catch {
          // Transient attach/evaluate failure while SW initializes; retry until deadline.
        }
      }
      await new Promise(r => setTimeout(r, 125));
    }
    return null;
  } catch {
    return null;
  } finally {
    if (cdp && extId) {
      await cdp.send('Extensions.uninstall', { id: extId }).catch(() => {});
    }
    cdp?.close();
  }
}
