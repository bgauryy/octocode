// Plan step conditions: wait until the page is ready and matches an exact URL, visible selector and/or text.
import { setTimeout as sleep } from 'node:timers/promises';
import type { Session } from '../cdp-connection.mjs';
import type { CdpExceptionDetails } from '../cdp-types.mjs';
import { errorMessage } from '../error-message.mjs';
import type { ConditionResult, PageCondition } from './plan-types.mjs';

/** The message of a Runtime exceptionDetails payload. */
export const exceptionMessage = (details: CdpExceptionDetails): string =>
  details.exception?.description || details.text;

const conditionExpression = (condition: PageCondition) => `(() => {
        const c = ${JSON.stringify(condition)};
        const matchUrl = want => {
          if (!want) return true;
          if (location.href === want) return true;
          if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(want) || want.startsWith('//')) return false;
          try {
            if (new URL(want, location.href).href === location.href) return true;
            if (!want.includes('?') && !want.includes('#')) {
              return new URL(location.href).pathname.includes(want);
            }
            return false;
          } catch { return false; }
        };
        const visible = el => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return r.width > 0 && r.height > 0 && s.display !== 'none' && s.visibility !== 'hidden' && Number(s.opacity || '1') > 0; };
        const closedDialogs = [...document.querySelectorAll('dialog:not([open]), [role="dialog"][aria-hidden="true"]')];
        const inClosedDialog = closedDialogs.some(d =>
          (c.selector && (d.matches?.(c.selector) || Boolean(d.querySelector?.(c.selector)))) ||
          (c.text && (d.textContent || '').includes(c.text))
        );
        const grids = [...document.querySelectorAll('[role="grid"], [role="treegrid"], [aria-rowcount], [aria-colcount], [data-virtualized], .ReactVirtualized__Grid')];
        const hasVirtualizedGrid = Boolean(c.selector || c.text) && grids.some(g => {
          const totalRows = Number(g.getAttribute('aria-rowcount') || '0');
          const mountedRows = g.querySelectorAll('[role="row"], tr').length;
          const totalCols = Number(g.getAttribute('aria-colcount') || '0');
          const mountedCols = g.querySelectorAll('[role="gridcell"], [role="columnheader"], td, th').length;
          return (
            g.hasAttribute('data-virtualized') ||
            g.classList.contains('ReactVirtualized__Grid') ||
            (totalRows > 0 && totalRows > mountedRows) ||
            (totalCols > 0 && totalCols > mountedCols)
          );
        });
        const bodyText = document.body?.innerText || '';
        return { ready: document.readyState !== 'loading', complete: document.readyState === 'complete', url: location.href, title: document.title,
          bodyLen: bodyText.length, inClosedDialog, hasVirtualizedGrid,
          matched: matchUrl(c.url) && (!c.selector || [...document.querySelectorAll(c.selector)].some(visible)) && (!c.text || bodyText.includes(c.text)) };
      })()`;

// A navigation that replaces the context reads as "not yet"; any other failure stops the wait.
async function evaluateCondition(
  cdp: Pick<Session, 'send'>,
  condition: PageCondition
) {
  type ConditionProbe = {
    ready: boolean;
    complete?: boolean;
    url: string;
    title: string;
    bodyLen?: number;
    inClosedDialog?: boolean;
    hasVirtualizedGrid?: boolean;
    matched: boolean;
  };
  try {
    return await cdp.send<ConditionProbe>('Runtime.evaluate', {
      returnByValue: true,
      expression: conditionExpression(condition),
    });
  } catch (error) {
    if (
      !/context.*destroyed|Cannot find context|Inspected target navigated/i.test(
        errorMessage(error)
      )
    )
      throw error;
    return undefined;
  }
}

/** Where the page was at the last poll, for the timeout message. */
const pageState = (value: { url?: string; title?: string; ready?: boolean }) =>
  `; page was ${value.ready ? 'ready' : 'still loading'} at ${JSON.stringify(value.url ?? '')} titled ${JSON.stringify(value.title ?? '')}`;

const blockedHint = (value?: {
  inClosedDialog?: boolean;
  hasVirtualizedGrid?: boolean;
}): string | undefined => {
  if (value?.inClosedDialog) {
    return 'target is inside a closed <dialog> — open the dialog trigger before waiting';
  }
  if (value?.hasVirtualizedGrid) {
    return 'virtualized grid mounts only visible rows — scroll the container before waiting on off-screen content';
  }
  return undefined;
};

/** Polls until the condition holds; returns { ready, url, matched, elapsedMs } or throws on timeout naming the page state. */
export async function waitCondition(
  cdp: Pick<Session, 'send'>,
  condition: PageCondition,
  timeoutMs: number,
  log: (line: string) => void
): Promise<ConditionResult> {
  const started = Date.now();
  let progress = 0;
  let observed:
    | {
        url?: string;
        title?: string;
        ready?: boolean;
        inClosedDialog?: boolean;
        hasVirtualizedGrid?: boolean;
      }
    | undefined;
  let prevBodyLen: number | undefined;
  let stablePolls = 0;
  do {
    const response = await evaluateCondition(cdp, condition);
    if (response?.exceptionDetails)
      throw new Error(exceptionMessage(response.exceptionDetails));
    const value = response?.result?.value;
    if (value) observed = value;
    if (value?.ready && value.matched) {
      return {
        ready: value.ready,
        url: value.url,
        matched: value.matched,
        elapsedMs: Date.now() - started,
      };
    }
    const settledSameBody =
      Boolean(value?.complete && value.ready) &&
      prevBodyLen !== undefined &&
      value?.bodyLen === prevBodyLen;
    stablePolls = settledSameBody ? stablePolls + 1 : 0;
    const elapsed = Date.now() - started;
    const hint = blockedHint(value);
    if (
      hint &&
      timeoutMs > 1500 &&
      elapsed >= 1200 &&
      stablePolls >= 3
    ) {
      throw new Error(
        `Condition blocked (${hint}): ${JSON.stringify(condition)}${pageState(value!)}`
      );
    }
    prevBodyLen = value?.bodyLen;
    if (Date.now() - started >= progress) {
      log(
        `[PROGRESS] waiting condition=${JSON.stringify(condition)} elapsedMs=${Date.now() - started}`
      );
      progress += 1000;
    }
    const sleepMs = Math.min(100, timeoutMs - (Date.now() - started));
    if (sleepMs <= 0) break;
    await sleep(sleepMs);
  } while (Date.now() - started < timeoutMs);
  const hint = blockedHint(observed);
  const cause = hint ? ` (${hint})` : '';
  throw new Error(
    `Condition timed out${cause}: ${JSON.stringify(condition)}${observed ? pageState(observed) : ''}`
  );
}
