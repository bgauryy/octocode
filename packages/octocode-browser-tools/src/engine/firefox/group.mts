// `group open|add|list|close` on Firefox: named tab groups, private ones in their own BiDi user context
// (separate cookies and storage). The group records live in <state dir>/firefox-groups-<port>.json (owner-only).
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { stateDirFor } from '../session-registry.mjs';
import { DEFAULT_OCTOCODE_GROUP } from '../visual-tab-group.mjs';
import type { BidiClient } from './bidi.mjs';

type GroupRecord = { userContext?: string; tabs: string[] };
type GroupFile = { groups: Record<string, GroupRecord> };
export type GroupArgs = {
  action: string;
  name?: string;
  urls: string[];
  private: boolean;
  background: boolean;
  newWindow: boolean;
  tab?: string;
};

export const groupsFile = (workspace: string, port: string) =>
  join(stateDirFor(workspace), `firefox-groups-${port}.json`);

export function readGroups(workspace: string, port: string): GroupFile {
  const file = groupsFile(workspace, port);
  if (!existsSync(file)) return { groups: {} };
  try {
    const parsed = JSON.parse(readFileSync(file, 'utf8')) as GroupFile;
    return parsed && typeof parsed.groups === 'object'
      ? { groups: Object.assign(Object.create(null), parsed.groups) }
      : { groups: {} };
  } catch {
    return { groups: {} };
  }
}

function writeGroups(workspace: string, port: string, state: GroupFile) {
  writeFileSync(groupsFile(workspace, port), JSON.stringify(state), {
    mode: 0o600,
  });
}

const valueOf = (args: readonly string[], flag: string) => {
  const at = args.indexOf(flag);
  return at >= 0 && args[at + 1] && !args[at + 1].startsWith('--')
    ? args[at + 1]
    : undefined;
};
const ACTIONS = ['open', 'add', 'list', 'close'];
const NAME =
  /^[\p{L}\p{N}\p{Extended_Pictographic}._-]+(?: [\p{L}\p{N}\p{Extended_Pictographic}._-]+)*$/u;
const URL_PATTERN = /^(https?:\/\/[^\s,]+|about:blank)$/;

/** Validated `group` argv (the same flags as Chrome's), or a one-line refusal. */
export function parseGroupArgs(args: readonly string[]): GroupArgs {
  const action = args[0] ?? '';
  if (!ACTIONS.includes(action))
    throw new Error(`group needs one action: ${ACTIONS.join(', ')}`);
  const name = valueOf(args, '--name');
  if (name !== undefined && (name.length > 64 || !NAME.test(name)))
    throw new Error(
      'group name: 1-64 chars (letters, digits, emoji, . _ -, or single internal spaces)'
    );
  const urlsText = valueOf(args, '--urls');
  const urls = urlsText === undefined ? [] : urlsText.split(',');
  for (const url of urls)
    if (!URL_PATTERN.test(url))
      throw new Error(`--urls entries must be http(s) or about:blank: ${url}`);
  if (action === 'add' && name === undefined)
    throw new Error('add needs --name');
  if (action === 'add' && !urls.length) throw new Error('add needs --urls');
  const tab = valueOf(args, '--tab');
  if (action === 'close' && name === undefined && tab === undefined)
    throw new Error('close needs --name or --tab');
  return {
    action,
    name,
    urls,
    private: !args.includes('--no-private'),
    background: args.includes('--background'),
    newWindow: args.includes('--new-window'),
    tab,
  };
}

type Tree = {
  contexts: { context: string; url: string; parent: string | null }[];
};

async function topLevel(client: BidiClient) {
  const tree = (await client.send('browsingContext.getTree')) as Tree;
  return new Map(
    tree.contexts.filter(c => c.parent === null).map(c => [c.context, c.url])
  );
}

async function openTabs(
  client: BidiClient,
  record: GroupRecord,
  urls: string[],
  request: GroupArgs
) {
  const rows: { url: string; targetId: string; status: string }[] = [];
  for (const url of urls.length ? urls : ['about:blank']) {
    const created = (await client.send('browsingContext.create', {
      type: request.newWindow ? 'window' : 'tab',
      background: request.background,
      ...(record.userContext ? { userContext: record.userContext } : {}),
    })) as { context: string };
    record.tabs.push(created.context);
    try {
      if (url !== 'about:blank')
        await client.send(
          'browsingContext.navigate',
          { context: created.context, url, wait: 'complete' },
          30000
        );
      rows.push({ url, targetId: created.context, status: 'loaded' });
    } catch (error) {
      rows.push({
        url,
        targetId: created.context,
        status: `error: ${error instanceof Error ? error.message : String(error)}`,
      });
    }
  }
  return rows;
}

async function closeTab(client: BidiClient, context: string) {
  await client
    .send('browsingContext.close', { context })
    .catch(() => undefined);
}

/** Runs one group action against the Firefox of `port`; returns the reply object. */
export async function runGroup(
  client: BidiClient,
  workspace: string,
  port: string,
  request: GroupArgs
): Promise<Record<string, unknown>> {
  const state = readGroups(workspace, port);
  const live = await topLevel(client);
  // Records of tabs the user closed are dropped.
  for (const record of Object.values(state.groups))
    record.tabs = record.tabs.filter(id => live.has(id));
  if (request.action === 'list') {
    writeGroups(workspace, port, state);
    return {
      groups: Object.entries(state.groups).map(([name, record]) => ({
        name,
        private: Boolean(record.userContext),
        tabs: record.tabs.map(targetId => ({
          targetId,
          url: live.get(targetId) ?? '',
          alive: true,
        })),
      })),
    };
  }
  if (request.action === 'open') {
    const name = request.name ?? DEFAULT_OCTOCODE_GROUP;
    if (state.groups[name])
      throw new Error(
        `group ${JSON.stringify(name)} exists: use add to open more tabs in it`
      );
    const record: GroupRecord = { tabs: [] };
    if (request.private) {
      const created = (await client.send('browser.createUserContext', {})) as {
        userContext: string;
      };
      record.userContext = created.userContext;
    }
    state.groups[name] = record;
    let tabs;
    try {
      tabs = await openTabs(client, record, request.urls, request);
    } catch (error) {
      for (const id of record.tabs) await closeTab(client, id);
      if (record.userContext)
        await client
          .send('browser.removeUserContext', {
            userContext: record.userContext,
          })
          .catch(() => undefined);
      throw error;
    }
    writeGroups(workspace, port, state);
    return { group: name, private: Boolean(record.userContext), tabs };
  }
  if (request.action === 'add') {
    const name = request.name as string;
    const record = state.groups[name];
    if (!record)
      throw new Error(`No group ${JSON.stringify(name)}: open it first`);
    const tabs = await openTabs(client, record, request.urls, request);
    writeGroups(workspace, port, state);
    return { group: name, private: Boolean(record.userContext), tabs };
  }
  // close
  if (request.tab !== undefined) {
    const owner = Object.entries(state.groups).find(([, record]) =>
      record.tabs.includes(request.tab as string)
    );
    if (request.name !== undefined && owner?.[0] !== request.name)
      throw new Error(
        `Tab ${request.tab} is not in group ${JSON.stringify(request.name)}`
      );
    await closeTab(client, request.tab);
    if (owner) owner[1].tabs = owner[1].tabs.filter(id => id !== request.tab);
    writeGroups(workspace, port, state);
    return {
      ...(owner ? { group: owner[0] } : {}),
      closedTab: request.tab,
    };
  }
  const name = request.name as string;
  const record = state.groups[name];
  if (!record) throw new Error(`No group ${JSON.stringify(name)}`);
  for (const id of record.tabs) await closeTab(client, id);
  if (record.userContext)
    await client
      .send('browser.removeUserContext', { userContext: record.userContext })
      .catch(() => undefined);
  delete state.groups[name];
  writeGroups(workspace, port, state);
  return { group: name, closed: true, closedTabs: record.tabs.length };
}

/** The tab of `--group NAME [--group-index N]`, for run, snapshot and other tab-bound commands. */
export function groupTab(
  workspace: string,
  port: string,
  name: string,
  index: number,
  liveTabs: ReadonlySet<string>
): string {
  const record = readGroups(workspace, port).groups[name];
  if (!record)
    throw new Error(`No group ${JSON.stringify(name)}; tabs groups lists them`);
  const tabs = record.tabs.filter(id => liveTabs.has(id));
  const tab = tabs[index];
  if (!tab)
    throw new Error(
      `Group ${JSON.stringify(name)} has ${tabs.length} open tab(s); --group-index ${index} is out of range`
    );
  return tab;
}
