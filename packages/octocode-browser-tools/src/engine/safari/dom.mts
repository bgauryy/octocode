// Target resolution and DOM actions on a Safari page.
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  actionCachePath,
  DESCRIBE_ELEMENT_FN,
  isCacheLabel,
  readCacheEntry,
  writeCacheEntry,
} from '../action-cache.mjs';
import { keyCombo, typeKeys } from '../firefox/keys.mjs';
import {
  ELEMENT_PREVIEW,
  ELEMENT_STATE,
  FILL,
  FIND_BY_ROLE_NAME,
  FOCUS,
  INPUT_KIND,
  SCROLL_INTO_VIEW,
  SCROLL_PAGE,
  SELECT_OPTION,
} from './page-scripts.mjs';
import { isDetached, type NodeRef, type SfPage } from './page.mjs';
import type { RefsFile } from './refs.mjs';
import { SafariError, type DialogPolicy } from './webdriver.mjs';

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
  toRef?: string;
  toSelector?: string;
  cache?: string;
  preview?: boolean;
  dialog?: DialogPolicy;
};
type ElementState = {
  connected: boolean;
  visible: boolean;
  disabled: boolean;
  tag: string;
  role: string;
  name: string;
  checked: boolean | null;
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

const sleep = (ms: number) =>
  new Promise(resolveSleep => setTimeout(resolveSleep, ms));

/** The element nodes a target names right now (no waiting). */
async function candidates(
  page: SfPage,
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
  const value = (await page.call('FIND_BY_ROLE_NAME', FIND_BY_ROLE_NAME, {
    role: t.role,
    name: t.name,
    exact: t.exact === true,
  })) as { matches: NodeRef[]; how: string };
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
  'clear',
  'select',
  'check',
  'uncheck',
]);
/** Actions that work on an element the user cannot see (file inputs are usually hidden). */
const ALLOWS_HIDDEN = new Set(['focus', 'upload']);

/** Waits for the target to exist, be visible and (for input actions) enabled. */
export async function resolveTarget(
  page: SfPage,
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
        .call('ELEMENT_STATE', ELEMENT_STATE, {}, node)
        .catch(error => {
          if (isDetached(error)) return { connected: false };
          throw error;
        })) as ElementState;
      if (!state.connected) {
        if (t.ref !== undefined)
          throw new Error(
            `Ref ${t.ref} is detached from the page: take a new snapshot`
          );
        reason = `${describeTarget(t)} is detached`;
      } else if (!state.visible && !ALLOWS_HIDDEN.has(action))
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

const moveTo = (node: NodeRef, duration = 0) => ({
  type: 'pointerMove',
  x: 0,
  y: 0,
  duration,
  origin: { 'element-6066-11e4-a52e-4f735466cecf': node.sharedId },
});
const press = (button: number) => [
  { type: 'pointerDown', button },
  { type: 'pointerUp', button },
];

/** Resolves the cached locator of an act step whose own target missed; undefined when there is none. */
async function healFromCache(
  page: SfPage,
  step: ActStep,
  refs: RefsFile | undefined
) {
  if (!isCacheLabel(step.cache)) return undefined;
  const origin = String(await page.evaluate('location.origin'));
  const entry = readCacheEntry(actionCachePath(), origin, step.cache);
  if (!entry) return undefined;
  const attempts: [TargetSpec, 'selector' | 'role+name'][] = [
    ...(entry.selector
      ? ([[{ selector: entry.selector }, 'selector']] as [
          TargetSpec,
          'selector',
        ][])
      : []),
    ...(entry.role && entry.name
      ? ([
          [{ role: entry.role, name: entry.name, exact: true }, 'role+name'],
        ] as [TargetSpec, 'role+name'][])
      : []),
  ];
  for (const [spec, via] of attempts) {
    try {
      const found = await resolveTarget(page, spec, refs, step.action);
      return { ...found, healed: { cache: step.cache, via } };
    } catch {
      // Try the next locator.
    }
  }
  return undefined;
}

/** Remembers the element an act step used under its cache label (locator facts only). */
async function rememberElement(
  page: SfPage,
  step: ActStep,
  node: NodeRef,
  state: ElementState
) {
  if (!isCacheLabel(step.cache)) return;
  const described = (await page.callOn(
    'DESCRIBE_ELEMENT',
    DESCRIBE_ELEMENT_FN,
    node
  )) as { selector: string; tag: string };
  const origin = String(await page.evaluate('location.origin'));
  writeCacheEntry(actionCachePath(), origin, step.cache, {
    selector: described.selector,
    role: state.role,
    name: state.name,
    tag: described.tag || state.tag,
  });
}

type DialogRecord = {
  message: string;
  accepted: boolean | null;
  handled: string;
  promptText?: string;
};

/** Runs an action; a JavaScript dialog it raises is handled by the step's policy (default dismiss) and reported. */
async function withDialog<T>(
  page: SfPage,
  policy: DialogPolicy | undefined,
  run: () => Promise<T>
): Promise<{ result?: T; dialog?: DialogRecord }> {
  let result: T | undefined;
  let blocked: unknown;
  try {
    result = await run();
  } catch (error) {
    if (
      !(error instanceof SafariError) ||
      error.code !== 'unexpected alert open'
    )
      throw error;
    blocked = error;
  }
  // A dialog raised by the action may open a moment after the command returned.
  let dialog: DialogRecord | undefined = await page.wd.handleAlert(
    policy ?? 'dismiss',
    2000
  );
  if (!dialog && !blocked) {
    await sleep(80);
    dialog = await page.wd.handleAlert(policy ?? 'dismiss', 2000);
  }
  if (blocked && !dialog)
    // The driver already dismissed it under its own prompt behavior.
    dialog = {
      message: (blocked as SafariError).message,
      accepted: null,
      handled: 'dismissed by safaridriver',
    };
  return { result, dialog };
}

/** Runs one act step; returns a small record of what was done. */
export async function performAct(
  page: SfPage,
  step: ActStep,
  refs: RefsFile | undefined
): Promise<Record<string, unknown>> {
  const { action } = step;
  if (step.preview) return previewAct(page, step, refs);
  const guarded = await withDialog(page, step.dialog, () =>
    dispatchAct(page, step, refs)
  );
  return {
    ...guarded.result,
    ...(guarded.dialog ? { dialog: guarded.dialog } : {}),
    action,
  };
}

async function previewAct(
  page: SfPage,
  step: ActStep,
  refs: RefsFile | undefined
) {
  const { action } = step;
  if (!hasTarget(step)) {
    if (action === 'press' || action === 'scroll')
      return {
        action,
        dispatched: false,
        done: 'previewed',
        preview: { action, formFields: [] },
      };
    throw new Error('preview needs ref, selector, role or name');
  }
  const { node, state } = await resolveTarget(page, step, refs, action);
  const details = (await page.call(
    'ELEMENT_PREVIEW',
    ELEMENT_PREVIEW,
    {},
    node
  )) as { bounds: unknown; formFields: unknown[] };
  return {
    action,
    dispatched: false,
    done: 'previewed',
    preview: {
      action,
      tag: state.tag,
      ...(state.role ? { role: state.role } : {}),
      ...(state.name ? { name: state.name } : {}),
      bounds: details.bounds,
      formFields: details.formFields,
    },
  };
}

async function dispatchAct(
  page: SfPage,
  step: ActStep,
  refs: RefsFile | undefined
): Promise<Record<string, unknown>> {
  const { action } = step;
  if (action === 'press' && !hasTarget(step)) {
    if (!step.key) throw new Error('press needs key');
    await page.keys(keyCombo(step.key));
    return { key: step.key };
  }
  if (action === 'scroll' && !hasTarget(step)) {
    const value = (await page.call('SCROLL_PAGE', SCROLL_PAGE, {
      value: step.value,
    })) as { scrollY: number };
    return { ...value };
  }
  let resolved: Awaited<ReturnType<typeof resolveTarget>> & {
    healed?: unknown;
  };
  try {
    resolved = await resolveTarget(page, step, refs, action);
  } catch (error) {
    const healed = await healFromCache(page, step, refs);
    if (!healed) throw error;
    resolved = healed;
  }
  const { node, state } = resolved;
  const target = {
    tag: state.tag,
    role: state.role || undefined,
    name: state.name || undefined,
  };
  const scroll = () =>
    page.call('SCROLL_INTO_VIEW', SCROLL_INTO_VIEW, {}, node);
  switch (action) {
    case 'click':
      await scroll();
      await page.click(node);
      break;
    case 'dblclick':
      await scroll();
      await page.pointer([moveTo(node), ...press(0), ...press(0)]);
      break;
    case 'rightclick':
      await scroll();
      await page.pointer([moveTo(node), ...press(2)]);
      break;
    case 'hover':
      await scroll();
      await page.pointer([moveTo(node)]);
      break;
    case 'fill':
      if (step.value === undefined) throw new Error('fill needs value');
      await page.call('FILL', FILL, { value: String(step.value) }, node);
      break;
    case 'clear':
      await page.call('FILL', FILL, { value: '' }, node);
      break;
    case 'type':
      if (step.value === undefined) throw new Error('type needs value');
      await page.call('FOCUS', FOCUS, {}, node);
      await page.keys(typeKeys(String(step.value)));
      break;
    case 'press':
      if (!step.key) throw new Error('press needs key');
      await page.call('FOCUS', FOCUS, {}, node);
      await page.keys(keyCombo(step.key));
      break;
    case 'select':
      if (step.value === undefined)
        throw new Error('select needs value (an option value or label)');
      await page.call(
        'SELECT_OPTION',
        SELECT_OPTION,
        { value: step.value },
        node
      );
      break;
    case 'check':
    case 'uncheck': {
      if (state.checked === null)
        throw new Error(
          `${action} needs a checkbox, radio or switch, got <${state.tag}>`
        );
      const want = action === 'check';
      if (state.checked !== want) {
        await scroll();
        await page.click(node);
        const after = (await page.call(
          'ELEMENT_STATE',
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
      if (!(await page.call('FOCUS', FOCUS, {}, node)))
        throw new Error(`${describeTarget(step)} could not take focus`);
      break;
    case 'scroll':
      await scroll();
      break;
    case 'upload': {
      if (step.value === undefined)
        throw new Error('upload needs value (a file path)');
      if ((await page.call('INPUT_KIND', INPUT_KIND, {}, node)) !== 'file')
        throw new Error(
          `upload needs an <input type="file">, got <${state.tag}>`
        );
      const files = String(step.value)
        .split('\n')
        .map(file => resolve(file));
      for (const file of files)
        if (!existsSync(file))
          throw new Error(`upload file not found: ${file}`);
      await page.sendKeys(node, files.join('\n'));
      break;
    }
    case 'drag': {
      if (step.toRef === undefined && step.toSelector === undefined)
        throw new Error('drag needs toRef or toSelector');
      const destination = await resolveTarget(
        page,
        { ref: step.toRef, selector: step.toSelector },
        refs,
        'hover'
      );
      await scroll();
      await page.pointer([
        moveTo(node),
        { type: 'pointerDown', button: 0 },
        moveTo(destination.node, 150),
        { type: 'pointerUp', button: 0 },
      ]);
      break;
    }
    default:
      throw new Error(`Unsupported action ${action}`);
  }
  await rememberElement(page, step, node, state).catch(error =>
    process.stderr.write(
      `[SAFARI] cache ${step.cache} not written: ${error instanceof Error ? error.message : String(error)}\n`
    )
  );
  return {
    target,
    ...(resolved.healed ? { healed: resolved.healed } : {}),
  };
}
