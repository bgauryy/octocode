// Target resolution and DOM actions on a Firefox page.
import { keyCombo, typeKeys } from './keys.mjs';
import {
  ELEMENT_STATE,
  FILL,
  FIND_BY_ROLE_NAME,
  FOCUS,
  SCROLL_INTO_VIEW,
  SCROLL_PAGE,
  SELECT_OPTION,
} from './page-scripts.mjs';
import { fromRemote, type FfPage, type NodeRef } from './page.mjs';
import type { RefsFile } from './refs.mjs';

export type TargetSpec = {
  ref?: string;
  selector?: string;
  role?: string;
  name?: string;
  nth?: number;
  exact?: boolean;
};
export type ActStep = TargetSpec & {
  action: string;
  value?: string | number | boolean;
  key?: string;
  /** Remembered-locator label: the step heals through it when its own target no longer matches. */
  cache?: string;
  /** Describe the element and its form without acting. */
  preview?: boolean;
};
type ElementState = {
  connected: boolean;
  visible: boolean;
  disabled: boolean;
  tag: string;
  role: string;
  name: string;
  checked: boolean | null;
  inputType?: string;
};

export const hasTarget = (t: TargetSpec) =>
  t.ref !== undefined ||
  t.selector !== undefined ||
  t.role !== undefined ||
  t.name !== undefined;

export const describeTarget = (t: TargetSpec) =>
  t.ref
    ? `ref ${t.ref}`
    : t.selector
      ? `selector ${JSON.stringify(t.selector)}`
      : `${t.role ?? 'element'}${t.name === undefined ? '' : ` ${JSON.stringify(t.name)}`}`;

const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/** The element nodes a target names right now (no waiting). */
async function candidates(
  page: FfPage,
  t: TargetSpec,
  refs: RefsFile | undefined
): Promise<NodeRef[]> {
  if (t.ref !== undefined) {
    const row = refs?.refs[t.ref];
    if (!row)
      throw new Error(
        `Unknown ref ${t.ref}: take a snapshot first (refs belong to the latest snapshot of this page)`
      );
    if (refs && refs.context !== page.context)
      throw new Error(
        `Ref ${t.ref} belongs to another tab (${refs.context}); snapshot this tab first`
      );
    return [{ sharedId: row.sharedId }];
  }
  if (t.selector !== undefined) return page.locateCss(t.selector);
  if (t.role === undefined && t.name === undefined)
    throw new Error('act needs ref, selector, role or name');
  // BiDi's accessibility locator matches the exact accessible name; the page script adds the substring fallback.
  if (t.role !== undefined && t.name !== undefined) {
    const exact = await page.locateAccessible(t.role, t.name).catch(() => []);
    if (exact.length) return exact;
  }
  const found = await page.call(FIND_BY_ROLE_NAME, {
    role: t.role,
    name: t.name,
    exact: t.exact === true,
  });
  const value = fromRemote(found) as {
    matches: { sharedId: string }[];
    how: string;
  };
  const nodes = value.matches.map(m => ({ sharedId: m.sharedId }));
  if (value.how === 'substring' && nodes.length > 1 && t.nth === undefined)
    throw new Error(
      `${describeTarget(t)} matches ${nodes.length} elements by substring; pass exact or nth (0-based) to pick one`
    );
  return nodes;
}

const NEEDS_ENABLED = new Set([
  'click',
  'dblclick',
  'rightclick',
  'fill',
  'type',
  'select',
  'check',
  'uncheck',
]);

/** Waits for the target to exist, be visible and (for input actions) enabled. */
export async function resolveTarget(
  page: FfPage,
  t: TargetSpec,
  refs: RefsFile | undefined,
  action: string
): Promise<{ node: NodeRef; state: ElementState }> {
  let reason = `No element matched ${describeTarget(t)}`;
  for (;;) {
    const nodes = await candidates(page, t, refs);
    const node = nodes[t.nth ?? 0];
    if (node) {
      const state = (await page
        .callValue(ELEMENT_STATE, {}, node)
        .catch(error => {
          // A shared id that no longer resolves is a detached node.
          if (/no such node|stale|not found/i.test(String(error)))
            return { connected: false };
          throw error;
        })) as ElementState;
      if (!state.connected) {
        if (t.ref !== undefined)
          throw new Error(
            `Ref ${t.ref} is detached from the page: take a new snapshot`
          );
        reason = `${describeTarget(t)} is detached`;
      } else if (!state.visible && action !== 'focus' && action !== 'upload')
        reason = `${describeTarget(t)} is not visible`;
      else if (state.disabled && NEEDS_ENABLED.has(action))
        reason = `${describeTarget(t)} is disabled`;
      else return { node, state };
    } else if (nodes.length && t.nth !== undefined)
      reason = `${describeTarget(t)} has ${nodes.length} matches; nth ${t.nth} is out of range`;
    if (page.remaining() <= 200)
      throw new Error(`${reason} (waited for it until the step deadline)`);
    await sleep(150);
  }
}

const POINT = { type: 'pointerMove', x: 0, y: 0 };
const moveTo = (node: NodeRef) => ({
  ...POINT,
  origin: { type: 'element', element: { sharedId: node.sharedId } },
});
const press = (button: number) => [
  { type: 'pointerDown', button },
  { type: 'pointerUp', button },
];

/** Runs one act step; returns a small record of what was done. */
export async function performAct(
  page: FfPage,
  step: ActStep,
  refs: RefsFile | undefined
) {
  const { action } = step;
  if (action === 'press' && !hasTarget(step)) {
    if (!step.key) throw new Error('press needs key');
    await page.keys(keyCombo(step.key));
    return { action, key: step.key };
  }
  if (action === 'scroll' && !hasTarget(step)) {
    const value = (await page.callValue(SCROLL_PAGE, {
      value: step.value,
    })) as { scrollY: number };
    return { action, ...value };
  }
  const { node, state } = await resolveTarget(page, step, refs, action);
  const target = {
    tag: state.tag,
    role: state.role || undefined,
    name: state.name || undefined,
  };
  switch (action) {
    case 'click':
      await page.callValue(SCROLL_INTO_VIEW, {}, node);
      await page.pointer([moveTo(node), ...press(0)]);
      break;
    case 'dblclick':
      await page.callValue(SCROLL_INTO_VIEW, {}, node);
      await page.pointer([moveTo(node), ...press(0), ...press(0)]);
      break;
    case 'rightclick':
      await page.callValue(SCROLL_INTO_VIEW, {}, node);
      await page.pointer([moveTo(node), ...press(2)]);
      break;
    case 'hover':
      await page.callValue(SCROLL_INTO_VIEW, {}, node);
      await page.pointer([moveTo(node)]);
      break;
    case 'fill':
      if (step.value === undefined) throw new Error('fill needs value');
      await page.callValue(FILL, { value: String(step.value) }, node);
      break;
    case 'type':
      if (step.value === undefined) throw new Error('type needs value');
      await page.callValue(FOCUS, {}, node);
      await page.keys(typeKeys(String(step.value)));
      break;
    case 'press':
      if (!step.key) throw new Error('press needs key');
      await page.callValue(FOCUS, {}, node);
      await page.keys(keyCombo(step.key));
      break;
    case 'select':
      if (step.value === undefined)
        throw new Error('select needs value (an option value or label)');
      await page.callValue(SELECT_OPTION, { value: step.value }, node);
      break;
    case 'check':
    case 'uncheck': {
      if (state.checked === null)
        throw new Error(
          `${action} needs a checkbox, radio or switch, got <${state.tag}>`
        );
      const want = action === 'check';
      if (state.checked !== want) {
        await page.callValue(SCROLL_INTO_VIEW, {}, node);
        await page.pointer([moveTo(node), ...press(0)]);
        const after = (await page.callValue(
          ELEMENT_STATE,
          {},
          node
        )) as ElementState;
        if (after.checked !== want)
          throw new Error(
            `${action} did not change the control (it is ${after.checked ? 'checked' : 'unchecked'})`
          );
      }
      break;
    }
    case 'focus':
      if (!(await page.callValue(FOCUS, {}, node)))
        throw new Error(`${describeTarget(step)} could not take focus`);
      break;
    case 'scroll':
      await page.callValue(SCROLL_INTO_VIEW, {}, node);
      break;
    default:
      throw new Error(`Unsupported action ${action}`);
  }
  return { action, target };
}
