// Wait conditions: polled page state until every named condition holds or the step deadline passes.
import {
  describeTarget,
  hasTarget,
  resolveTarget,
  type TargetSpec,
} from './dom.mjs';
import { PAGE_STATE } from './page-scripts.mjs';
import type { SfPage } from './page.mjs';
import type { RefsFile } from './refs.mjs';
import { SafariError } from './webdriver.mjs';

export type Condition = {
  text?: string;
  selector?: string;
  url?: string;
  expression?: string;
  loadState?: string;
  value?: string | number | boolean;
  target?: TargetSpec;
};
type State = {
  url: string;
  path: string;
  ready: string;
  textHit: boolean | null;
  selector?: boolean;
};

const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/** Exact URL, path, or substring match: the forms the plan's `url` condition accepts. */
export const urlMatches = (want: string, state: Pick<State, 'url' | 'path'>) =>
  state.url === want || state.path === want || state.url.includes(want);

async function holds(
  page: SfPage,
  c: Condition,
  refs: RefsFile | undefined
): Promise<string | undefined> {
  const state = (await page.call('PAGE_STATE', PAGE_STATE, {
    text: c.text,
    selector: c.selector,
  })) as State;
  if (c.loadState === 'load' && state.ready !== 'complete')
    return `document is ${state.ready}`;
  if (c.text !== undefined && !state.textHit)
    return `text ${JSON.stringify(c.text)} not on the page`;
  if (c.selector !== undefined && !state.selector)
    return `selector ${JSON.stringify(c.selector)} not visible`;
  if (c.url !== undefined && !urlMatches(c.url, state))
    return `url is ${state.url}, not ${c.url}`;
  if (
    c.expression !== undefined &&
    !(await page.evaluate(`(${c.expression})`, true))
  )
    return `expression ${JSON.stringify(c.expression)} is falsy`;
  if (c.target && hasTarget(c.target)) {
    const probe = await resolveTarget(page, c.target, refs, 'focus').then(
      () => undefined,
      (error: Error) => error.message
    );
    if (probe) return probe;
    if (c.value !== undefined) {
      const { node } = await resolveTarget(page, c.target, refs, 'focus');
      const text = await page.call(
        'ELEMENT_TEXT',
        'function(el) { return el.innerText ?? el.textContent ?? ""; }',
        {},
        node
      );
      if (!String(text).includes(String(c.value)))
        return `${describeTarget(c.target)} does not contain ${JSON.stringify(String(c.value))}`;
    }
  }
  return undefined;
}

/** Polls until the condition holds; throws WAIT_TIMEOUT with the last unmet reason. */
export async function waitFor(
  page: SfPage,
  c: Condition,
  refs: RefsFile | undefined
): Promise<void> {
  let last = 'no state read yet';
  for (;;) {
    try {
      const unmet = await holds(page, c, refs);
      if (!unmet) return;
      last = unmet;
    } catch (error) {
      // A navigation can destroy the page mid-poll; keep waiting for the next state. A dead session cannot recover.
      if (error instanceof SafariError && error.code === 'invalid session id')
        throw error;
      last = error instanceof Error ? error.message : String(error);
    }
    if (page.remaining() <= 150) throw new Error(`WAIT_TIMEOUT: ${last}`);
    await sleep(120);
  }
}
