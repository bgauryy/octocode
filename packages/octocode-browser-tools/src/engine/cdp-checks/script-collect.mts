import type { Session } from '../cdp-connection.mjs';
import type { CdpFrameTree } from '../cdp-types.mjs';
import { navigationEvents } from '../navigation-events.mjs';

/** One script Chrome parsed, with the Debugger.scriptParsed fields the recipes report. */
export type ScriptRow = {
  scriptId: string;
  url: string;
  length: number;
  hash: string;
  sourceMapURL: string;
  isModule: boolean;
  hasSourceURL: boolean;
  startLine: number;
  endLine: number;
  executionContextId: number | null;
  frameId?: string;
};

/** Starts collecting every Debugger.scriptParsed (Debugger.enable replays scripts that already exist). */
export async function collectScripts(cdp: Session) {
  const scripts = new Map<string, ScriptRow>();
  cdp.on('Debugger.scriptParsed', e => {
    if (scripts.has(e.scriptId)) return;
    scripts.set(e.scriptId, {
      scriptId: e.scriptId,
      url: typeof e.url === 'string' ? e.url : '',
      length: e.length ?? 0,
      hash: e.hash ?? '',
      sourceMapURL: typeof e.sourceMapURL === 'string' ? e.sourceMapURL : '',
      isModule: Boolean(e.isModule),
      hasSourceURL: Boolean(e.hasSourceURL),
      startLine: e.startLine ?? 0,
      endLine: e.endLine ?? 0,
      executionContextId:
        typeof e.executionContextId === 'number' ? e.executionContextId : null,
      ...(typeof e.executionContextAuxData?.frameId === 'string'
        ? { frameId: e.executionContextAuxData.frameId }
        : {}),
    });
  });
  await cdp.send('Debugger.enable', {});
  await cdp.send('Debugger.setSkipAllPauses', { skip: true });
  return scripts;
}

/** Navigates or reloads after script listeners attach; readiness requires that document's load. */
export async function loadAndSettle(
  cdp: Session,
  action: { url?: string; reload?: boolean },
  scripts: Map<string, ScriptRow>,
  timeoutMs = 15000
) {
  if (!action.url && !action.reload) return;
  await cdp.send('Page.enable');
  await cdp.send('Page.setLifecycleEventsEnabled', { enabled: true });
  const previous = action.url
    ? undefined
    : (await cdp.send('Page.getFrameTree')).frameTree.frame;
  const events = navigationEvents(cdp, 'load');
  const replayed = new Map(scripts);
  scripts.clear();
  try {
    let loaded: boolean;
    if (action.url) {
      const navigation = await cdp.send('Page.navigate', { url: action.url });
      if (navigation.errorText)
        throw new Error(`Navigation failed: ${navigation.errorText}`);
      // A hash/history navigation does not replace the scripts Debugger.enable replayed.
      if (!navigation.loaderId)
        for (const [id, script] of replayed)
          if (!scripts.has(id)) scripts.set(id, script);
      loaded = await events.wait(navigation, timeoutMs);
    } else {
      await cdp.send('Page.reload', { ignoreCache: true });
      loaded = await events.waitForReload(
        { frameId: previous!.id, loaderId: previous!.loaderId ?? '' },
        timeoutMs
      );
    }
    if (!loaded)
      throw new Error('Script document load did not complete within timeout');
  } finally {
    events.dispose();
  }
}

/** The document URLs of every frame: a script reported under one of these is inline in that document. */
export async function documentUrls(cdp: Session) {
  const urls = new Set<string>();
  try {
    const walk = (node?: CdpFrameTree) => {
      if (!node) return;
      if (node.frame?.url) urls.add(node.frame.url);
      for (const child of node.childFrames ?? []) walk(child);
    };
    walk((await cdp.send('Page.getFrameTree')).frameTree);
  } catch {
    // No frame tree (a non-page target): only url-less scripts count as inline.
  }
  return urls;
}
