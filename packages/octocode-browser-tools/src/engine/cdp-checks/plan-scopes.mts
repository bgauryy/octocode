// Where a plan step runs: the attached target, an explicit flattened session, or a child frame
// (an isolated iframe target, or a same-process frame selected by its owner element).
import { pageOwner } from '../target-owner.mjs';
import { setTimeout as sleep } from 'node:timers/promises';
import type {
  EventHandler,
  Handler,
  Payload,
  WildcardHandler,
} from '../cdp-connection.mjs';
import type {
  DisposableScope,
  FrameScopes,
  FrameSelector,
  PlanScope,
} from './plan-types.mjs';

/** The Target.TargetInfo fields the frame lookup reads. */
type TargetRow = {
  targetId: string;
  type: string;
  url: string;
  parentId?: string;
};
/** What a scoped session targets: a TargetInfo, or `{ targetId: null, type: 'session' }`. */
type ScopeTarget = { targetId: string | null; type: string };
type FrameTree = {
  frame: { id: string; url: string };
  childFrames?: FrameTree[];
};

/** A connection view that routes commands and events through one flattened session. */
export function scopedSession(
  cdp: PlanScope,
  target: ScopeTarget,
  sessionId: string
): DisposableScope {
  const listeners = new Map<string, Map<Handler, Handler>>();
  return {
    ...cdp,
    targetInfo: {
      ...target,
      id: target.targetId ?? undefined,
      targetId: target.targetId ?? undefined,
      sessionId,
    },
    async foreground() {
      if (cdp.targetInfo.type === 'browser') {
        const { targetInfo } = await cdp.send(
          'Target.getTargetInfo',
          {},
          sessionId
        );
        const { targetInfos } = await cdp.send('Target.getTargets');
        const owner = pageOwner<TargetRow>(
          targetInfos,
          targetInfo.targetId
            ? {
                targetId: targetInfo.targetId,
                type: targetInfo.type ?? 'other',
                url: targetInfo.url ?? '',
                parentId: targetInfo.parentId ?? targetInfo.parentFrameId,
              }
            : undefined
        );
        if (!owner)
          throw new Error(
            'Cannot resolve the top-level page owner for this session; select the exact parent page target and scope its child frame'
          );
        return cdp.send('Target.activateTarget', { targetId: owner.targetId });
      }
      // Explicit sessions can belong to OOPIFs; foregrounding is parent-owned
      // unless the scoped target is known to be a top-level page.
      return target.type === 'page'
        ? cdp.send('Page.bringToFront', {}, sessionId)
        : cdp.foreground();
    },
    send(method: string, params: object = {}, childSession?: string) {
      return cdp.send(method, params, childSession ?? sessionId);
    },
    on(event: string, fn: EventHandler | WildcardHandler) {
      if (event === '*') return;
      const typed = fn as Handler;
      let registered = listeners.get(event);
      if (registered?.has(typed)) return;
      if (!registered) listeners.set(event, (registered = new Map()));
      // The handler's result is kept: the connection reports rejected async handlers.
      const wrapped: Handler = (params, meta = {}) =>
        meta.sessionId === sessionId ? typed(params, meta) : undefined;
      registered.set(typed, wrapped);
      cdp.on(event, wrapped);
    },
    off(event: string, fn: EventHandler | WildcardHandler) {
      if (event === '*') return;
      const registered = listeners.get(event);
      const wrapped = registered?.get(fn as Handler);
      if (registered && wrapped) {
        cdp.off(event, wrapped);
        registered.delete(fn as Handler);
        if (!registered.size) listeners.delete(event);
      }
    },
    dispose() {
      for (const [event, registered] of listeners)
        for (const wrapped of registered.values()) cdp.off(event, wrapped);
      listeners.clear();
    },
  };
}

async function inlineDocument(
  cdp: PlanScope,
  executionContextId: number,
  params: Payload
) {
  const evaluated = await cdp.send('Runtime.evaluate', {
    expression: 'document',
    contextId: executionContextId,
  });
  const objectId = evaluated.result?.objectId;
  if (evaluated.exceptionDetails || !objectId)
    throw new Error('Cannot resolve the selected inline frame document');
  try {
    const { nodeId } = await cdp.send('DOM.requestNode', { objectId });
    if (!Number.isSafeInteger(nodeId) || nodeId <= 0)
      throw new Error(
        'Selected inline frame document has no valid node identity'
      );
    const { node } = await cdp.send('DOM.describeNode', {
      nodeId,
      depth: params.depth ?? 1,
      pierce: params.pierce ?? false,
    });
    if (node?.nodeId !== nodeId || node.nodeType !== 9)
      throw new Error(
        'Selected inline frame document has no valid node identity'
      );
    return { root: node };
  } finally {
    await cdp.send('Runtime.releaseObject', { objectId }).catch(() => {});
  }
}

function inlineScope(
  cdp: PlanScope,
  frameTree: FrameTree,
  executionContextId: number
): DisposableScope {
  return {
    ...cdp,
    targetInfo: {
      ...cdp.targetInfo,
      frameId: frameTree.frame.id,
      url: frameTree.frame.url,
    },
    async send(method: string, params: Payload = {}, sessionId?: string) {
      if (sessionId) return cdp.send(method, params, sessionId);
      if (method === 'DOM.getDocument')
        return inlineDocument(cdp, executionContextId, params);
      if (
        method === 'DOM.getFlattenedDocument' ||
        method === 'DOM.performSearch'
      )
        throw new Error(
          `${method} cannot be restricted to the selected inline frame; use DOM.getDocument with node-based queries, or select an isolated frame session`
        );
      if (method === 'Runtime.evaluate')
        params = { ...params, contextId: executionContextId };
      if (method === 'DOM.resolveNode')
        params = { executionContextId, ...params };
      if (method === 'Accessibility.getFullAXTree')
        params = { ...params, frameId: frameTree.frame.id };
      if (method === 'Page.getFrameTree') return Promise.resolve({ frameTree });
      return cdp.send(method, params);
    },
    dispose() {},
  };
}

const findFrame = (tree: FrameTree, frameId: string): FrameTree | undefined =>
  tree.frame.id === frameId
    ? tree
    : (tree.childFrames || [])
        .map(child => findFrame(child, frameId))
        .find(Boolean);

function collectChildFrames(tree?: FrameTree): FrameTree[] {
  if (!tree?.childFrames?.length) return [];
  const out: FrameTree[] = [];
  for (const child of tree.childFrames) {
    out.push(child, ...collectChildFrames(child));
  }
  return out;
}

async function matchingInlineFrame(
  cdp: PlanScope,
  frame: FrameSelector
): Promise<DisposableScope | null> {
  if (cdp.targetInfo.type !== 'page') return null;
  await cdp.send('Page.enable');
  const tree = (await cdp.send('Page.getFrameTree'))?.frameTree as
    FrameTree | undefined;
  const matches = collectChildFrames(tree).filter(
    child =>
      (!frame.id || child.frame.id === frame.id) &&
      (!frame.url || child.frame.url.includes(frame.url))
  );
  if (matches.length > 1)
    throw new Error(
      `Ambiguous inline frame; select a candidate with frame.id, frame.selector, or a unique frame.url: ${JSON.stringify(matches.map(m => m.frame))}`
    );
  if (matches.length !== 1) return null;
  await cdp.send('DOM.enable');
  // Chromium's DOMAgent only assigns positive nodeIds to `DOM.requestNode` after `DOM.getDocument`
  // and the frame owner's pierced subtree have been pushed to the frontend map.
  await cdp.send('DOM.getDocument').catch(() => {});
  const owner = await cdp
    .send('DOM.getFrameOwner', { frameId: matches[0].frame.id })
    .catch(() => null);
  if (typeof owner?.nodeId === 'number' && owner.nodeId > 0) {
    await cdp
      .send('DOM.describeNode', {
        nodeId: owner.nodeId,
        depth: 1,
        pierce: true,
      })
      .catch(() => {});
  }
  const { executionContextId } = await cdp.send('Page.createIsolatedWorld', {
    frameId: matches[0].frame.id,
    worldName: 'octocode-browser-tools-execute',
  });
  return inlineScope(cdp, matches[0], executionContextId);
}

// A same-process frame, evaluated in an isolated world of the main connection.
async function selectorFrameScope(cdp: PlanScope, selector: string) {
  await cdp.send('DOM.enable');
  await cdp.send('Page.enable');
  const { root } = await cdp.send('DOM.getDocument');
  const { nodeIds } = await cdp.send('DOM.querySelectorAll', {
    nodeId: root.nodeId,
    selector,
  });
  if (nodeIds.length !== 1)
    throw new Error(
      `Frame selector needs exactly one match; found ${nodeIds.length}`
    );
  const { node } = await cdp.send('DOM.describeNode', { nodeId: nodeIds[0] });
  if (!node.frameId)
    throw new Error('Frame selector did not match a frame owner');
  const frameTree: FrameTree = (await cdp.send('Page.getFrameTree')).frameTree;
  const selected = findFrame(frameTree, node.frameId);
  if (!selected)
    throw new Error(
      'Frame is outside this session; use isolated frame id or URL'
    );
  const { executionContextId } = await cdp.send('Page.createIsolatedWorld', {
    frameId: node.frameId,
    worldName: 'octocode-browser-tools-execute',
  });
  return inlineScope(cdp, selected, executionContextId);
}

/** The attached target and every target nested below it. */
function relatedTargets(targetInfos: TargetRow[], rootId: string) {
  const related = new Set<string | undefined>([rootId]);
  for (let changed = true; changed;) {
    changed = false;
    for (const target of targetInfos)
      if (related.has(target.parentId) && !related.has(target.targetId)) {
        related.add(target.targetId);
        changed = true;
      }
  }
  return related;
}

async function matchingFrames(cdp: PlanScope, frame: FrameSelector) {
  const targetInfos: TargetRow[] = (await cdp.send('Target.getTargets'))
    .targetInfos;
  const related = relatedTargets(targetInfos, cdp.targetInfo.id ?? '');
  const matches = targetInfos.filter(
    t =>
      t.type === 'iframe' &&
      related.has(t.targetId) &&
      (!frame.id || t.targetId === frame.id) &&
      (!frame.url || t.url.includes(frame.url))
  );
  if (matches.length > 1)
    throw new Error(
      `Ambiguous iframe target; select a candidate with frame.id or a unique frame.url: ${JSON.stringify(matches)}`
    );
  return matches;
}

async function attachFrame(
  cdp: PlanScope,
  target: TargetRow,
  scopes: FrameScopes
) {
  const attached = scopes.get(target.targetId);
  if (attached) return attached.scope;
  const { sessionId } = await cdp.send('Target.attachToTarget', {
    targetId: target.targetId,
    flatten: true,
  });
  const scope = scopedSession(cdp, target, sessionId);
  scopes.set(target.targetId, { scope, sessionId });
  return scope;
}

/** The scope for a step's frame; isolated OOPIF targets and same-process inline frames are polled until timeoutMs. */
export async function frameScope(
  cdp: PlanScope,
  frame: FrameSelector,
  {
    timeoutMs,
    scopes,
    log,
    allowInline = true,
  }: {
    timeoutMs: number;
    scopes: FrameScopes;
    log: (line: string) => void;
    allowInline?: boolean;
  }
): Promise<DisposableScope> {
  if (frame.selector) return selectorFrameScope(cdp, frame.selector);
  const started = Date.now();
  let nextProgress = 0;
  for (;;) {
    const matches = await matchingFrames(cdp, frame);
    if (matches.length === 1) return attachFrame(cdp, matches[0], scopes);
    if (allowInline) {
      const inline = await matchingInlineFrame(cdp, frame);
      if (inline) return inline;
    }
    if (Date.now() - started >= timeoutMs)
      throw new Error('Iframe target not found within timeout');
    if (Date.now() - started >= nextProgress) {
      log(`[PROGRESS] waiting iframe elapsedMs=${Date.now() - started}`);
      nextProgress += 1000;
    }
    await sleep(100);
  }
}
