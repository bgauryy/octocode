// Trusted CDP input for one located element: pointer approach, clicks, drag, keys, typing and uploads.
import { isAbsolute, resolve } from 'path';
import {
  buildTypingEvents,
  buildKeyPressEvents,
  buildScrollEvents,
  runEventSequence,
} from '../human-input.mjs';
import { DONE } from './dom-config.mjs';
import { FOCUSED_FN } from './dom-page-scripts.mjs';
import { resolveRefEntry } from './dom-locate.mjs';
import { errorMessage } from '../error-message.mjs';
import { COMPOSED_PARENT_JS } from '../dom-actionability.mjs';
import { setTimeout as sleep } from 'node:timers/promises';
import type { Payload, Session } from '../cdp-connection.mjs';
import type { DomStep, StepDetails } from './dom-types.mjs';

type Rect = { x: number; y: number; width: number; height: number };
/** A node to measure: by object handle, backend id, or document node id. */
type NodeTarget =
  { objectId: string } | { backendNodeId: number } | { nodeId: number };
type Point = { cx: number; cy: number; rect?: Rect };

const mouse = (cdp: Session, params: Payload) =>
  cdp.send('Input.dispatchMouseEvent', params);

// Main-frame viewport coordinates; also right inside same-process iframes, where
// getBoundingClientRect is frame-local.
async function centerOf(
  cdp: Session,
  target: NodeTarget | null,
  fallbackRect?: Rect | null
): Promise<Point> {
  const quads = target
    ? await cdp.send('DOM.getContentQuads', target).catch(() => null)
    : null;
  const q = quads?.quads?.[0];
  if (q) {
    const xs = [q[0], q[2], q[4], q[6]];
    const ys = [q[1], q[3], q[5], q[7]];
    const x = Math.min(...xs);
    const y = Math.min(...ys);
    const width = Math.max(...xs) - x;
    const height = Math.max(...ys) - y;
    return {
      cx: Math.round(x + width / 2),
      cy: Math.round(y + height / 2),
      rect: { x, y, width, height },
    };
  }
  if (!fallbackRect) throw new Error('element has no box (not rendered)');
  const r = fallbackRect;
  return {
    cx: Math.round(r.x + r.width / 2),
    cy: Math.round(r.y + r.height / 2),
    rect: r,
  };
}

async function dropPoint(cdp: Session, step: DomStep) {
  if (step.toRef)
    return centerOf(cdp, {
      backendNodeId: resolveRefEntry(cdp, step.toRef).backendDOMNodeId,
    });
  const { root } = await cdp.send('DOM.getDocument', { depth: 0 });
  const { nodeIds } = await cdp.send('DOM.querySelectorAll', {
    nodeId: root.nodeId,
    selector: step.toSelector,
  });
  if (nodeIds.length !== 1)
    throw Object.assign(
      new Error(
        nodeIds.length
          ? `Ambiguous drag destination ${step.toSelector}: ${nodeIds.length} matches; select one destination`
          : `drag destination ${step.toSelector} matched nothing`
      ),
      { inputNotDispatched: true }
    );
  return centerOf(cdp, { nodeId: nodeIds[0] });
}

async function dragPath(
  cdp: Session,
  from: Point,
  to: Point,
  dragData: () => unknown
) {
  await mouse(cdp, { type: 'mouseMoved', x: from.cx, y: from.cy });
  await mouse(cdp, {
    type: 'mousePressed',
    x: from.cx,
    y: from.cy,
    button: 'left',
    buttons: 1,
    clickCount: 1,
  });
  const n = 12;
  for (let i = 1; i <= n; i++) {
    const x = Math.round(from.cx + ((to.cx - from.cx) * i) / n);
    const y = Math.round(from.cy + ((to.cy - from.cy) * i) / n);
    await mouse(cdp, { type: 'mouseMoved', x, y, button: 'left', buttons: 1 });
    await sleep(16);
  }
  const data = dragData();
  if (data)
    for (const type of ['dragEnter', 'dragOver', 'drop'])
      await cdp.send('Input.dispatchDragEvent', {
        type,
        x: to.cx,
        y: to.cy,
        data,
      });
  await mouse(cdp, {
    type: 'mouseReleased',
    x: to.cx,
    y: to.cy,
    button: 'left',
    buttons: 0,
    clickCount: 1,
  });
}

// Pointer drag; native HTML5 drag-and-drop is intercepted and replayed as dragEnter/dragOver/drop.
async function performDrag(cdp: Session, from: Point, to: Point) {
  let dragData: unknown = null;
  const onDrag = ({ data }: { data: unknown }) => {
    dragData = data;
  };
  cdp.on('Input.dragIntercepted', onDrag);
  await cdp.send('Input.setInterceptDrags', { enabled: true }).catch(() => {});
  try {
    await dragPath(cdp, from, to, () => dragData);
  } finally {
    await cdp
      .send('Input.setInterceptDrags', { enabled: false })
      .catch(() => {});
    cdp.off('Input.dragIntercepted', onDrag);
  }
  return dragData ? 'html5' : 'pointer';
}

// Resolve the actual viewport hit into the target's realm (the frame scope supplies its context).
// Never recompute a local rect center: wrapped inline targets can have several content quads.
async function hitsTarget(
  cdp: Session,
  objectId: string,
  x: number,
  y: number
) {
  let hitObjectId: string | undefined;
  try {
    // DOM.getContentQuads and Input.dispatchMouseEvent use visual-viewport CSS coordinates,
    // whereas DOM.getNodeForLocation hit-tests in root-document page coordinates (viewport + pageX/pageY).
    const layout = await cdp.send('Page.getLayoutMetrics').catch(() => null);
    const vp = layout?.cssVisualViewport ?? layout?.cssLayoutViewport;
    const pageX = vp?.pageX ?? 0;
    const pageY = vp?.pageY ?? 0;
    const loc = await cdp.send('DOM.getNodeForLocation', {
      x: Math.round(x + (Number.isFinite(pageX) ? pageX : 0)),
      y: Math.round(y + (Number.isFinite(pageY) ? pageY : 0)),
      includeUserAgentShadowDOM: false,
      ignorePointerEventsNone: false,
    });
    if (!loc.backendNodeId) throw new Error('Hit test returned no node');
    const resolved = await cdp.send('DOM.resolveNode', {
      backendNodeId: loc.backendNodeId,
    });
    hitObjectId = resolved.object?.objectId;
    if (!hitObjectId) throw new Error('Hit node could not be resolved');
    const hit = await cdp.send('Runtime.callFunctionOn', {
      objectId,
      functionDeclaration: `function (hit) {
        ${COMPOSED_PARENT_JS}
        function containsComposed(parent, node) {
          for (let current = node; current; current = composedParent(current))
            if (current === parent) return true;
          return false;
        }
        if (!this.isConnected || !hit) return false;
        if (containsComposed(this, hit) || containsComposed(hit, this)) return true;
        for (let node = hit; node; node = composedParent(node)) {
          if (node.control && containsComposed(this, node.control)) return true;
          if (this.control && containsComposed(node, this.control)) return true;
        }
        for (let node = this; node; node = composedParent(node)) {
          if (node.control && containsComposed(hit, node.control)) return true;
        }
        return false;
      }`,
      arguments: [{ objectId: hitObjectId }],
      returnByValue: true,
    });
    if (hit.exceptionDetails)
      throw new Error(
        hit.exceptionDetails.exception?.description || hit.exceptionDetails.text
      );
    if (typeof hit.result?.value !== 'boolean')
      throw new Error('Target hit test returned no ownership result');
    return hit.result.value;
  } catch (error) {
    throw Object.assign(
      new Error(`Cannot verify pointer target: ${errorMessage(error)}`),
      { inputNotDispatched: true }
    );
  } finally {
    if (hitObjectId && hitObjectId !== objectId)
      await cdp
        .send('Runtime.releaseObject', { objectId: hitObjectId })
        .catch(() => {});
  }
}

// Move directly to the observed point, then re-aim with straight moves until the point under
// the mouse is the target (a hover effect can shift layout).
async function approach(
  cdp: Session,
  start: Point,
  {
    target,
    objectId,
    details,
    deadlineAt,
  }: {
    target: NodeTarget | null;
    objectId: string | null;
    details: StepDetails;
    deadlineAt: number;
  }
) {
  let at = start;
  await mouse(cdp, { type: 'mouseMoved', x: at.cx, y: at.cy });
  do {
    const again = (await centerOf(cdp, target, null)) ?? at;
    const moved = Math.abs(again.cx - at.cx) + Math.abs(again.cy - at.cy) > 2;
    if (
      !moved &&
      (!objectId || (await hitsTarget(cdp, objectId, again.cx, again.cy)))
    )
      return again;
    details.reaimed = true;
    await mouse(cdp, { type: 'mouseMoved', x: again.cx, y: again.cy });
    await sleep(50);
    at = again;
  } while (Date.now() < deadlineAt);
  throw Object.assign(
    new Error(
      'Target remained covered or moved during pointer approach; no click was dispatched'
    ),
    { inputNotDispatched: true }
  );
}

async function click(
  cdp: Session,
  { cx, cy }: Point,
  clickCount: number,
  button: 'left' | 'right' = 'left',
  holdMs = 0
) {
  const at = { x: cx, y: cy, button };
  const buttons = button === 'right' ? 2 : 1;
  await mouse(cdp, { type: 'mousePressed', ...at, buttons, clickCount });
  if (holdMs > 0) await sleep(holdMs);
  await mouse(cdp, { type: 'mouseReleased', ...at, buttons: 0, clickCount });
}

async function dispatchAction(
  cdp: Session,
  step: DomStep,
  details: StepDetails,
  at: Point
) {
  const action = step.action;
  if (action === 'hover') {
    await mouse(cdp, { type: 'mouseMoved', x: at.cx, y: at.cy });
    if (step.holdMs && step.holdMs > 0) await sleep(step.holdMs);
    return;
  }
  if (action === 'press')
    await runEventSequence(cdp, buildKeyPressEvents(step.key));
  else if (action === 'scroll')
    await runEventSequence(
      cdp,
      buildScrollEvents(at.cx, at.cy, Number(step.value))
    );
  else if (action === 'drag') {
    const to = await dropPoint(cdp, step);
    details.dragKind = await performDrag(cdp, at, to);
  } else if (action === 'rightclick')
    await click(cdp, at, 1, 'right', step.holdMs ?? 0);
  else
    for (const clickCount of action === 'dblclick' ? [1, 2] : [1])
      await click(
        cdp,
        at,
        clickCount,
        'left',
        clickCount === 1 && action === 'click' ? (step.holdMs ?? 0) : 0
      );
}

async function hasFocus(cdp: Session, objectId: string) {
  const focused = await cdp.send('Runtime.callFunctionOn', {
    objectId,
    functionDeclaration: FOCUSED_FN,
    returnByValue: true,
  });
  return !focused.exceptionDetails && focused.result?.value === true;
}

/** Selects and replaces text through native editing; false when focus moved away. */
async function enterText(
  cdp: Session,
  step: DomStep,
  details: StepDetails,
  objectId: string | null
) {
  if (!objectId) return false;
  await cdp.send('DOM.focus', { objectId });
  if (!(await hasFocus(cdp, objectId))) return false;
  // The protocol's editing command avoids platform shortcuts and page selection
  // mutation. Page key handlers may cancel it or redirect focus; final value
  // verification remains authoritative, and replacement never follows lost focus.
  await cdp.send('Input.dispatchKeyEvent', {
    type: 'rawKeyDown',
    commands: ['selectAll'],
  });
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp' });
  if (!(await hasFocus(cdp, objectId))) return false;
  const hadText = (details.before?.value ?? '') !== '';
  if (hadText || step.value === '')
    await runEventSequence(cdp, buildKeyPressEvents('Delete'));
  if (step.value === '') return true;
  if (step.action === 'fill')
    await cdp.send('Input.insertText', { text: step.value });
  else
    await runEventSequence(
      cdp,
      buildTypingEvents(step.value, { instant: true })
    );
  return true;
}

async function upload(
  cdp: Session,
  step: DomStep,
  details: StepDetails,
  objectId: string | null,
  deadlineAt: number
) {
  const files = step.value
    .split('|')
    .map(f => f.trim())
    .filter(Boolean)
    .map(f => (isAbsolute(f) ? f : resolve(f)));
  if (!files.length) return 'no-files';
  if (!details.fileChooserTrigger) {
    await cdp.send('DOM.setFileInputFiles', { files, objectId });
    return DONE.upload;
  }
  const target = objectId ? { objectId } : null;
  let at = await centerOf(cdp, target, details.bbox);
  at = await approach(cdp, at, { target, objectId, details, deadlineAt });
  await cdp.send('Page.enable').catch(() => {});
  let resolveChooser: ((ev: Payload | null) => void) | null = null;
  const chooserWaitMs = Math.max(250, Math.min(2500, deadlineAt - Date.now()));
  const chooserPromise = new Promise<Payload | null>(res => {
    resolveChooser = res;
    setTimeout(() => res(null), chooserWaitMs).unref();
  });
  const onChooser = (ev: Payload) => {
    resolveChooser?.(ev ?? {});
  };
  cdp.on('Page.fileChooserOpened', onChooser);
  await cdp.send('Page.setInterceptFileChooserDialog', { enabled: true });
  let opened: Payload | null = null;
  try {
    await click(cdp, at, 1);
    opened = await chooserPromise;
  } finally {
    cdp.off('Page.fileChooserOpened', onChooser);
    await cdp
      .send('Page.setInterceptFileChooserDialog', { enabled: false })
      .catch(() => {});
  }
  const backendNodeId =
    typeof opened?.backendNodeId === 'number'
      ? opened.backendNodeId
      : undefined;
  if (backendNodeId === undefined) {
    if (opened) {
      details.error =
        'Control opened a File System Access picker without a DOM <input type="file"> backendNodeId';
    }
    return 'not-file-input';
  }
  await cdp.send('DOM.setFileInputFiles', { files, backendNodeId });
  let inputObjId: string | undefined;
  try {
    const resolved = await cdp.send('DOM.resolveNode', { backendNodeId });
    inputObjId = resolved.object?.objectId;
    if (inputObjId) {
      const read = await cdp.send('Runtime.callFunctionOn', {
        objectId: inputObjId,
        functionDeclaration:
          "function() { return [...(this.files ?? [])].map(f => f.name).join(', '); }",
        returnByValue: true,
      });
      if (typeof read.result?.value === 'string') {
        details.chooserFiles = read.result.value;
      }
    }
  } catch {
    // Non-fatal; DOM.setFileInputFiles succeeded on backendNodeId.
  } finally {
    if (inputObjId)
      await cdp
        .send('Runtime.releaseObject', { objectId: inputObjId })
        .catch(() => {});
  }
  return DONE.upload;
}

/** Performs a pending step with trusted input; returns its operation (DONE on success). */
export async function performTrusted(
  cdp: Session,
  step: DomStep,
  details: StepDetails,
  objectId: string | null,
  deadlineAt: number
) {
  const action = step.action;
  if (action === 'upload')
    return upload(cdp, step, details, objectId, deadlineAt);
  if (
    action === 'press' &&
    !objectId &&
    !step.ref &&
    !step.role &&
    !step.name &&
    !step.selector
  ) {
    await runEventSequence(cdp, buildKeyPressEvents(step.key));
    return DONE.press;
  }
  if (action === 'focus' || action === 'press') {
    if (!objectId) return 'not-focused';
    await cdp.send('DOM.focus', { objectId });
    if (!(await hasFocus(cdp, objectId))) return 'not-focused';
    if (action === 'press')
      await runEventSequence(cdp, buildKeyPressEvents(step.key));
    return DONE[action];
  }
  const target = objectId ? { objectId } : null;
  let at = await centerOf(cdp, target, details.bbox);
  if (!['press', 'scroll', 'drag', 'hover'].includes(action))
    at = await approach(cdp, at, { target, objectId, details, deadlineAt });
  await dispatchAction(cdp, step, details, at);
  if (
    (action === 'fill' || action === 'type') &&
    !(await enterText(cdp, step, details, objectId))
  )
    return 'not-focused';
  return DONE[action];
}
