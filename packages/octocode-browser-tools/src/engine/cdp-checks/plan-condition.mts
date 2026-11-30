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
        return { ready: document.readyState !== 'loading', url: location.href, title: document.title,
          matched: matchUrl(c.url) && (!c.selector || [...document.querySelectorAll(c.selector)].some(visible)) && (!c.text || document.body?.innerText.includes(c.text)) };
      })()`;

// A navigation that replaces the context reads as "not yet"; any other failure stops the wait.
async function evaluateCondition(
  cdp: Pick<Session, 'send'>,
  condition: PageCondition
) {
  type ConditionProbe = {
    ready: boolean;
    url: string;
    title: string;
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

/** Polls until the condition holds; returns { ready, url, matched, elapsedMs } or throws on timeout naming the page state. */
export async function waitCondition(
  cdp: Pick<Session, 'send'>,
  condition: PageCondition,
  timeoutMs: number,
  log: (line: string) => void
): Promise<ConditionResult> {
  const started = Date.now();
  let progress = 0;
  let observed: { url?: string; title?: string; ready?: boolean } | undefined;
  do {
    const response = await evaluateCondition(cdp, condition);
    if (response?.exceptionDetails)
      throw new Error(exceptionMessage(response.exceptionDetails));
    const value = response?.result?.value;
    if (value) observed = value;
    if (value?.ready && value.matched) {
      const { title: _title, ...state } = value;
      return { ...state, elapsedMs: Date.now() - started };
    }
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
  throw new Error(
    `Condition timed out: ${JSON.stringify(condition)}${observed ? pageState(observed) : ''}`
  );
}
