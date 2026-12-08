// Shared accessibility-tree ref collection (page-snapshot, dom-operations diff, annotated screenshots).
// Library: checks import it relatively; task scripts import .octocode/octocode-browser-tools/tmp/helpers/ax-snapshot.mjs
// (cdp-sandbox stages it there); never run as a CLI. Staged standalone: type imports only.
import type { Session } from './cdp-connection.mjs';
import type {
  AxNode,
  CollectOptions,
  FrameTree,
  RefRegion,
  RefUnit,
  SnapshotDocument,
} from './cdp-checks/dom-types.mjs';

type StackItem =
  | {
      node: AxNode | undefined;
      inControl: boolean;
      /** Under a control or a named heading/img: its text is already that ref's name. */
      covered?: boolean;
      exit?: undefined;
    }
  | { exit: true; region: RefRegion }
  | { exit: true; clickable: true; at: number };

const INTERACTIVE_ROLES = new Set([
  'button',
  'link',
  'textbox',
  'searchbox',
  'combobox',
  'checkbox',
  'radio',
  'switch',
  'slider',
  'spinbutton',
  'menuitem',
  'menuitemcheckbox',
  'menuitemradio',
  'tab',
  'option',
  'listbox',
  'treeitem',
]);
const REGION_ROLES = new Set([
  'banner',
  'navigation',
  'main',
  'complementary',
  'contentinfo',
  'search',
  'form',
  'region',
  'dialog',
  'alertdialog',
]);
const CLICKABLE_SKIP_ROLES = new Set([
  'RootWebArea',
  'Iframe',
  'heading',
  'img',
  'StaticText',
  'InlineTextBox',
  'LineBreak',
  'paragraph',
  'list',
]);
const NON_ELEMENT_AX_ROLES = new Set([
  'RootWebArea',
  'WebArea',
  'Iframe',
  'IframePresentational',
  'StaticText',
  'InlineTextBox',
  'LineBreak',
  'ListMarker',
]);

function matchesAxRole(
  nodeRole: string,
  wantedRole: string,
  hasName: boolean
): boolean {
  if (nodeRole === wantedRole) return true;
  if (
    (wantedRole === 'img' || wantedRole === 'image') &&
    (nodeRole === 'img' || nodeRole === 'image')
  )
    return true;
  if (wantedRole === 'table' && nodeRole === 'LayoutTable' && hasName)
    return true;
  if (wantedRole === 'row' && nodeRole === 'LayoutTableRow') return true;
  if (wantedRole === 'cell' && nodeRole === 'LayoutTableCell') return true;
  return false;
}
const MAX_NAME = 80;

/** Visible static text outside any ref row; `at` is how many refs precede it, `regions` its open landmarks. */
export type TextUnit = {
  text: string;
  at: number;
  regions: number[];
  backendDOMNodeId: number;
  frame?: string;
  frameTargetId?: string;
};

export const clip = (s: string, n: number) =>
  s.length > n ? `${s.slice(0, n - 1)}…` : s;
export const flat = (s?: string | number | null) =>
  String(s ?? '')
    .trim()
    .replace(/\s+/g, ' ');

async function fullTree(
  cdp: Session,
  params: { depth?: number; frameId?: string }
): Promise<AxNode[]> {
  let nodes: AxNode[] = (await cdp.send('Accessibility.getFullAXTree', params))
    .nodes;
  if (nodes.length < 10 && !params.frameId) {
    // The AX tree can lag a tick behind readyState right after navigation; one bounded retry.
    await new Promise(r => setTimeout(r, 500));
    const retry = await cdp.send('Accessibility.getFullAXTree', params);
    if (retry.nodes.length > nodes.length) nodes = retry.nodes;
  }
  return nodes;
}

// Main-frame AX nodes plus same-process child frames, each frame's ids prefixed so they cannot collide.
/** The AX nodes of an isolated iframe target, read over a flattened session that is detached again. */
async function isolatedAxNodes(
  cdp: Session,
  targetId: string,
  params: { depth?: number }
): Promise<AxNode[]> {
  const { sessionId } = await cdp.send('Target.attachToTarget', {
    targetId,
    flatten: true,
  });
  try {
    await cdp.send('DOM.enable', {}, sessionId);
    await cdp.send('Accessibility.enable', {}, sessionId);
    return (await cdp.send('Accessibility.getFullAXTree', params, sessionId))
      .nodes;
  } finally {
    await cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {});
  }
}

type DomNodeLite = {
  backendNodeId: number;
  frameId?: string;
  children?: DomNodeLite[];
  contentDocument?: DomNodeLite;
  shadowRoots?: DomNodeLite[];
};

/** The backend id of the <iframe> element that hosts a frame (an isolated frame's id is its target id). */
async function frameOwnerBackendId(cdp: Session, frameId: string) {
  try {
    return (await cdp.send('DOM.getFrameOwner', { frameId })).backendNodeId;
  } catch {
    const { root } = await cdp.send('DOM.getDocument', {
      depth: -1,
      pierce: true,
    });
    const stack: DomNodeLite[] = [root];
    for (let node = stack.pop(); node; node = stack.pop()) {
      if (node.frameId === frameId && !node.contentDocument)
        return node.backendNodeId;
      stack.push(
        ...(node.children ?? []),
        ...(node.shadowRoots ?? []),
        ...(node.contentDocument ? [node.contentDocument] : [])
      );
    }
    throw new Error('no <iframe> element owns this frame');
  }
}

async function axForest(cdp: Session, depth: number, findings: string[]) {
  const params = depth > 0 ? { depth } : {};
  const main = await fullTree(cdp, params);
  const frames: { ownerBackendId: number; nodes: AxNode[] }[] = [];
  const tree = await cdp.send('Page.getFrameTree').catch(() => null);
  const children: FrameTree['frame'][] = [];
  const walk = (ft: FrameTree | undefined) => {
    for (const c of ft?.childFrames ?? []) {
      children.push(c.frame);
      walk(c);
    }
  };
  walk(tree?.frameTree);
  const targets = await cdp.send('Target.getTargets').catch(() => null);
  // Descendant iframe targets by frame id (an isolated frame's id is its target id).
  const isolated = new Map<string, { targetId: string; url?: string }>();
  if (targets) {
    const targetList: {
      targetId?: string;
      type?: string;
      url?: string;
      parentId?: string;
    }[] = targets.targetInfos || [];
    const byId = new Map(targetList.map(t => [t.targetId, t]));
    const frameIds = new Set(children.map(f => f.id));
    const rootId = cdp.targetInfo?.id;
    const isDescendantIframe = (
      entry: (typeof targetList)[number]
    ): boolean => {
      if (entry.type !== 'iframe' || !rootId) return false;
      const seen = new Set<string>();
      let cur: (typeof targetList)[number] | undefined = entry;
      while (cur && cur.type === 'iframe') {
        if (!cur.parentId) return false;
        if (cur.parentId === rootId || frameIds.has(cur.parentId)) return true;
        if (cur.targetId) {
          if (seen.has(cur.targetId)) return false;
          seen.add(cur.targetId);
        }
        cur = byId.get(cur.parentId);
      }
      return false;
    };
    for (const target of targetList)
      if (target.targetId && isDescendantIframe(target))
        isolated.set(target.targetId, {
          targetId: target.targetId,
          url: target.url,
        });
  } else
    findings.push(
      'FRAME_TARGET_COVERAGE_UNAVAILABLE target discovery failed; isolated frames may require --list-targets'
    );

  for (const [i, frame] of children.entries()) {
    const tag = (n: AxNode): AxNode => ({
      ...n,
      nodeId: `f${i}:${n.nodeId}`,
      childIds: (n.childIds ?? []).map(c => `f${i}:${c}`),
      frameUrl: frame.url,
    });
    const isolatedTarget = isolated.get(frame.id);
    try {
      const owner = await cdp.send('DOM.getFrameOwner', { frameId: frame.id });
      if (isolatedTarget) {
        const nodes = await isolatedAxNodes(
          cdp,
          isolatedTarget.targetId,
          params
        );
        frames.push({
          ownerBackendId: owner.backendNodeId,
          nodes: nodes.map(n => ({
            ...tag(n),
            frameTargetId: isolatedTarget.targetId,
          })),
        });
        isolated.delete(frame.id);
        continue;
      }
      const nodes = (
        await cdp.send('Accessibility.getFullAXTree', {
          ...params,
          frameId: frame.id,
        })
      ).nodes.map(tag);
      frames.push({ ownerBackendId: owner.backendNodeId, nodes });
    } catch (error) {
      findings.push(
        isolatedTarget
          ? `FRAME_TARGET ${isolatedTarget.url} target=${isolatedTarget.targetId} (isolated process; inspect with --target ${isolatedTarget.targetId}): ${error instanceof Error ? error.message : String(error)}`
          : `FRAME_SKIPPED ${clip(frame.url || frame.id, 100)} (cross-origin or detached; attach to its target to inspect)`
      );
    }
  }
  // Isolated frames the parent's frame tree does not list: find the owner <iframe> in the DOM.
  let nextOrphan = 0;
  for (const target of isolated.values()) {
    try {
      const ownerBackendId = await frameOwnerBackendId(cdp, target.targetId);
      const prefix = `o${nextOrphan++}`;
      const nodes = await isolatedAxNodes(cdp, target.targetId, params);
      frames.push({
        ownerBackendId,
        nodes: nodes.map(n => ({
          ...n,
          nodeId: `${prefix}:${n.nodeId}`,
          childIds: (n.childIds ?? []).map(c => `${prefix}:${c}`),
          frameUrl: target.url,
          frameTargetId: target.targetId,
        })),
      });
    } catch (error) {
      findings.push(
        `FRAME_TARGET ${target.url} target=${target.targetId} (isolated process; inspect with --target ${target.targetId}): ${error instanceof Error ? error.message : String(error)}`
      );
    }
  }
  return { main, frames };
}

// AX `level` is an integer property; anything else reads as no level.
function headingLevel(property?: { value?: { value?: unknown } }) {
  const level = property?.value?.value;
  return typeof level === 'number' ? level : undefined;
}

// backendNodeId -> { pointerStart, handler, bounds } from one DOMSnapshot over all documents.
async function layoutInfo(cdp: Session) {
  const snapshot = await cdp.send('DOMSnapshot.captureSnapshot', {
    computedStyles: ['cursor'],
  });
  const documents: SnapshotDocument[] = snapshot.documents;
  const strings: string[] = snapshot.strings;
  const info = new Map<
    number,
    { pointerStart: boolean; handler: boolean; bounds: number[] | undefined }
  >();
  for (const doc of documents) {
    const { nodes, layout } = doc;
    const cursorOf = new Map<number, string>();
    const boundsOf = new Map<number, number[]>();
    layout.nodeIndex.forEach((nodeIdx, i) => {
      cursorOf.set(nodeIdx, strings[layout.styles[i]?.[0]] ?? '');
      boundsOf.set(nodeIdx, layout.bounds[i]);
    });
    const parentCursor = (idx: number) => {
      for (let p = nodes.parentIndex[idx]; p >= 0; p = nodes.parentIndex[p])
        if (cursorOf.has(p)) return cursorOf.get(p);
      return '';
    };
    nodes.backendNodeId.forEach((backendId, idx) => {
      if (nodes.nodeType[idx] !== 1) return;
      const attrs = nodes.attributes[idx] ?? [];
      let handler = false;
      for (let a = 0; a < attrs.length; a += 2) {
        const name = strings[attrs[a]];
        if (
          name === 'onclick' ||
          name === 'onmousedown' ||
          (name === 'tabindex' && strings[attrs[a + 1]] !== '-1')
        )
          handler = true;
      }
      const pointerStart =
        cursorOf.get(idx) === 'pointer' && parentCursor(idx) !== 'pointer';
      if (pointerStart || handler || boundsOf.has(idx))
        info.set(backendId, {
          pointerStart,
          handler,
          bounds: boundsOf.get(idx),
        });
    });
  }
  return info;
}

/**
 * Walk the page in document order and keep controls, headings, named images, regions, and
 * non-semantic clickables. Options: rootBackendId, viewport ({pageX,pageY,clientWidth,clientHeight}),
 * clickable (default true), depth.
 */
export async function collectRefs(
  cdp: Session,
  {
    rootBackendId = null,
    viewport = null,
    clickable = true,
    depth = -1,
    texts: wantTexts = false,
  }: CollectOptions & { texts?: boolean } = {}
) {
  await cdp.send('Accessibility.enable');
  await cdp.send('DOM.enable');
  const findings: string[] = [];
  const { main, frames } = await axForest(cdp, depth, findings);
  const all = [...main, ...frames.flatMap(f => f.nodes)];
  const byId = new Map(all.map(n => [n.nodeId, n]));
  const frameRoots = new Map<number, AxNode[]>();
  for (const f of frames) {
    const childIds = new Set(f.nodes.flatMap(n => n.childIds));
    frameRoots.set(
      f.ownerBackendId,
      f.nodes.filter(n => !childIds.has(n.nodeId))
    );
  }
  const layout =
    clickable || viewport ? await layoutInfo(cdp).catch(() => null) : null;
  const inViewport = (id: number) => {
    if (!viewport) return true;
    const b = layout?.get(id)?.bounds;
    if (!b) return false;
    const [x, y, w, h] = b;
    return (
      w > 0 &&
      h > 0 &&
      y + h > viewport.pageY &&
      y < viewport.pageY + viewport.clientHeight &&
      x + w > viewport.pageX &&
      x < viewport.pageX + viewport.clientWidth
    );
  };

  let starts: AxNode[];
  if (rootBackendId) {
    let start = all.find(
      n => n.backendDOMNodeId === rootBackendId && !n.frameTargetId
    );
    if (!start) {
      const partial = await cdp
        .send('Accessibility.getPartialAXTree', {
          backendNodeId: rootBackendId,
          fetchRelatives: false,
        })
        .catch(() => null);
      start = partial?.nodes
        ?.map((n: AxNode) => byId.get(n.nodeId))
        .find(Boolean);
    }
    if (!start)
      throw new Error(
        'root element has no accessibility node; try a parent selector'
      );
    starts = [start];
  } else {
    const childIds = new Set(main.flatMap(n => n.childIds ?? []));
    starts = main.filter(n => !childIds.has(n.nodeId));
  }

  const useful: (RefUnit | null)[] = [];
  const regions: RefRegion[] = [];
  const texts: TextUnit[] = [];
  const openRegions: number[] = [];
  const stack: StackItem[] = [...starts]
    .reverse()
    .map(node => ({ node, inControl: false }));
  const visited = new Set<string>();
  for (let item = stack.pop(); item; item = stack.pop()) {
    if (item.exit) {
      if ('region' in item) {
        item.region.end = useful.length;
        openRegions.pop();
      }
      // A clickable wrapper around real controls adds nothing: the controls are the targets.
      else if (
        useful
          .slice(item.at + 1)
          .some(u => u && u.interactive && u.role !== 'clickable')
      )
        useful.splice(item.at, 1, null);
      continue;
    }
    const node = item.node;
    if (!node || visited.has(node.nodeId)) continue;
    visited.add(node.nodeId);
    const role = node.role?.value ?? '';
    const name = flat(node.name?.value);
    const id = node.backendDOMNodeId;
    const visible = id && (node.frameTargetId || inViewport(id));
    const interactive = INTERACTIVE_ROLES.has(role);
    let labelled = false;
    if (!node.ignored && id && visible) {
      if (REGION_ROLES.has(role) && (role !== 'region' || name)) {
        const region = {
          role,
          name,
          backendDOMNodeId: id,
          start: useful.length,
          end: useful.length,
        };
        regions.push(region);
        openRegions.push(regions.length - 1);
        stack.push({ exit: true, region });
      }
      if (interactive || (name && ['heading', 'img'].includes(role))) {
        const level =
          role === 'heading'
            ? headingLevel(node.properties?.find(p => p.name === 'level'))
            : undefined;
        useful.push({
          role,
          name: clip(name, MAX_NAME),
          fullName: name,
          backendDOMNodeId: id,
          interactive,
          level,
          frame: node.frameUrl,
          frameTargetId: node.frameTargetId,
        });
        labelled = true;
      }
      if (
        wantTexts &&
        role === 'StaticText' &&
        name &&
        !item.covered &&
        !item.inControl
      )
        texts.push({
          text: name,
          at: useful.length,
          regions: [...openRegions],
          backendDOMNodeId: id,
          frame: node.frameUrl,
          frameTargetId: node.frameTargetId,
        });
    }
    // Non-semantic clickables (div with a click handler and cursor:pointer): Chrome often marks
    // them ignored/generic, so the role filter above never sees them.
    let isClickable = false;
    if (
      clickable &&
      id &&
      visible &&
      !interactive &&
      !item.inControl &&
      !CLICKABLE_SKIP_ROLES.has(role)
    ) {
      const l = node.frameTargetId ? undefined : layout?.get(id);
      const focusable = node.properties?.some(
        p => p.name === 'focusable' && p.value?.value
      );
      // Ignored only for being an uninteresting wrapper; aria-hidden/inert/invisible stays out.
      const hidden =
        node.ignored &&
        (node.ignoredReasons ?? []).some(
          r => !['uninteresting', 'presentationalRole'].includes(r.name)
        );
      const box = l?.bounds ? l.bounds[2] > 0 && l.bounds[3] > 0 : true;
      if (
        l &&
        !hidden &&
        box &&
        (l.pointerStart ||
          l.handler ||
          (focusable && !node.ignored && role === 'generic'))
      ) {
        isClickable = true;
        stack.push({ exit: true, clickable: true, at: useful.length });
        useful.push({
          role: 'clickable',
          name: clip(name, MAX_NAME),
          fullName: name,
          backendDOMNodeId: id,
          interactive: true,
          frame: node.frameUrl,
          frameTargetId: node.frameTargetId,
        });
      }
    }
    const inControl = item.inControl || interactive || isClickable;
    const kids = [...(node.childIds ?? [])];
    const frameKids = id ? (frameRoots.get(id) ?? []) : [];
    for (const child of [...kids.map(k => byId.get(k)), ...frameKids].reverse())
      stack.push({
        node: child,
        inControl,
        covered: item.covered || inControl || labelled,
      });
  }

  const kept: number[] = [0];
  for (const u of useful) kept.push(kept[kept.length - 1] + (u ? 1 : 0));
  return {
    useful: dropRemoved(useful, regions),
    texts: texts.map(t => ({ ...t, at: kept[t.at] })),
    regions,
    totalNodes: all.length,
    findings,
  };
}

// Drop wrappers removed by collectRefs and re-index region spans.
function dropRemoved(useful: (RefUnit | null)[], regions: RefRegion[]) {
  const keep: RefUnit[] = [];
  const remap: number[] = [];
  useful.forEach(u => {
    remap.push(keep.length);
    if (u) keep.push(u);
  });
  remap.push(keep.length);
  for (const r of regions) {
    r.start = remap[r.start];
    r.end = remap[r.end];
  }
  return keep;
}

/**
 * Collects accessible element candidates in document order for `role` / `name` lookups (`act` & `wait`).
 * - When `role` is given (except synthetic `'clickable'`), queries all non-ignored element AX nodes matching
 *   `role` across the main document and same-process child frames (including `table`, `menu`, `listitem`,
 *   `region`, `dialog`, `navigation`, `status`, etc., whether named by text, `aria-label`, or `aria-labelledby`).
 * - When `role` is omitted, returns interactive/heading/img/clickable `primary` refs first (so bare `name`
 *   prefers controls inside same-named landmark wrappers) plus non-generic named AX elements as `fallback`.
 */
export async function collectRoleCandidates(
  cdp: Session,
  role?: string
): Promise<{ primary: RefUnit[]; fallback: RefUnit[]; others?: RefUnit[] }> {
  if (role === 'clickable') {
    const { useful } = await collectRefs(cdp, {});
    return {
      primary: useful.filter(n => n.role === 'clickable'),
      fallback: [],
    };
  }
  await cdp.send('Accessibility.enable');
  await cdp.send('DOM.enable');
  const { main, frames } = await axForest(cdp, -1, []);
  const all = [...main, ...frames.flatMap(f => f.nodes)];
  const byId = new Map(all.map(n => [n.nodeId, n]));
  const frameRoots = new Map<number, AxNode[]>();
  for (const f of frames) {
    const childIds = new Set(f.nodes.flatMap(n => n.childIds ?? []));
    frameRoots.set(
      f.ownerBackendId,
      f.nodes.filter(n => !childIds.has(n.nodeId))
    );
  }
  const rootChildIds = new Set(main.flatMap(n => n.childIds ?? []));
  const starts = main.filter(n => !rootChildIds.has(n.nodeId));
  const stack: (AxNode | undefined)[] = [...starts].reverse();
  const visited = new Set<string>();
  const matched: RefUnit[] = [];
  // Named elements of other roles, from the same walk: a role miss names the role that holds the name.
  const others: RefUnit[] = [];

  for (let node = stack.pop(); node; node = stack.pop()) {
    if (visited.has(node.nodeId)) continue;
    visited.add(node.nodeId);
    const nodeRole = node.role?.value ?? '';
    const name = flat(node.name?.value);
    const id = node.backendDOMNodeId;
    if (!node.ignored && id && !NON_ELEMENT_AX_ROLES.has(nodeRole)) {
      if (
        role
          ? matchesAxRole(nodeRole, role, Boolean(name))
          : nodeRole !== 'generic' && Boolean(name)
      ) {
        matched.push({
          role:
            role && matchesAxRole(nodeRole, role, Boolean(name))
              ? role
              : nodeRole,
          name: clip(name, MAX_NAME),
          fullName: name,
          backendDOMNodeId: id,
          interactive: INTERACTIVE_ROLES.has(nodeRole),
          frame: node.frameUrl,
          frameTargetId: node.frameTargetId,
        });
      } else if (
        role &&
        name &&
        nodeRole !== 'generic' &&
        nodeRole !== 'StaticText'
      ) {
        others.push({
          role: nodeRole,
          name: clip(name, MAX_NAME),
          fullName: name,
          backendDOMNodeId: id,
          interactive: INTERACTIVE_ROLES.has(nodeRole),
          frame: node.frameUrl,
          frameTargetId: node.frameTargetId,
        });
      }
    }
    const kids = (node.childIds ?? []).map(k => byId.get(k));
    const frameKids = id ? (frameRoots.get(id) ?? []) : [];
    for (const child of [...kids, ...frameKids].reverse()) {
      if (child) stack.push(child);
    }
  }

  if (role) return { primary: matched, fallback: [], others };
  const { useful } = await collectRefs(cdp, {});
  return { primary: useful, fallback: matched };
}
