import type { Session } from './cdp-connection.mjs';

// A slotted node belongs to its slot in the composed tree before its light-DOM parent.
export const COMPOSED_PARENT_JS = `
  function composedParent(node) { return node.assignedSlot || node.parentNode || node.host || null; }
`;

// Shared browser-side actionability checks, interpolated into Runtime.evaluate
// expressions across the DOM-inspection checks.
export const ACTIONABILITY_HELPERS_JS = `
  ${COMPOSED_PARENT_JS}
  function containsComposed(parent, node) {
    for (let current = node; current; current = composedParent(current))
      if (current === parent) return true;
    return false;
  }
  function sameHitTarget(target, hit) {
    if (!target || !hit) return false;
    if (containsComposed(target, hit) || containsComposed(hit, target)) return true;
    for (let node = hit; node; node = composedParent(node)) {
      if (node.control && containsComposed(target, node.control)) return true;
      if (target.control && containsComposed(node, target.control)) return true;
    }
    for (let node = target; node; node = composedParent(node)) {
      if (node.control && containsComposed(hit, node.control)) return true;
    }
    return false;
  }
  function isVisible(el, rect, style) {
    const r = rect ?? el.getBoundingClientRect();
    const st = style ?? getComputedStyle(el);
    if (!r.width || !r.height || st.display === 'none' || st.visibility === 'hidden') return false;
    if (Number(st.opacity || '1') > 0) return true;
    return Boolean(el.labels?.length && [...el.labels].some(l => l !== el && isVisible(l)));
  }
  function isDisabled(el) {
    if (el.matches(':disabled') || el.getAttribute('aria-disabled') === 'true') return true;
    for (let node = el; node; node = composedParent(node))
      if (node.hasAttribute?.('inert')) return true;
    return false;
  }
`;

// The page navigated mid-evaluation, so the next poll retries. Staged standalone as a sandbox
// helper, so it narrows here instead of importing a shared error helper.
const isNavigationRace = (error: unknown) =>
  error instanceof Error &&
  /context.*destroyed|Cannot find context|Inspected target navigated/i.test(
    error.message
  );

// Readiness belongs to the current document, including authored about:blank/srcdoc pages.
// Navigation commit is the runner's responsibility; SPA rendering may continue afterward.
export async function waitForPageReady(
  cdp: Session,
  timeoutMs = 8000,
  { selector = '', text = '', state = 'interactive' } = {}
) {
  await cdp.send('Page.enable');
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    let evaluated:
      | {
          result?: { value?: { ready: string; content: boolean } };
          exceptionDetails?: {
            text?: string;
            exception?: { description?: string };
          };
        }
      | undefined;
    try {
      evaluated = await cdp.send<{ ready: string; content: boolean }>(
        'Runtime.evaluate',
        {
          expression: `(() => {
          const selector = ${JSON.stringify(selector)};
          const el = selector ? document.querySelector(selector) : null;
          const text = ${JSON.stringify(text)};
          return { ready: document.readyState,
            content: (!selector || Boolean(el)) && (!text || document.body?.innerText?.includes(text)) };
        })()`,
          returnByValue: true,
        }
      );
    } catch (error) {
      if (!isNavigationRace(error)) throw error;
    }
    if (evaluated?.exceptionDetails)
      throw new Error(
        evaluated.exceptionDetails.exception?.description ||
          evaluated.exceptionDetails.text
      );
    const current = evaluated?.result?.value;
    if (
      current &&
      current.content &&
      (state === 'complete'
        ? current.ready === 'complete'
        : ['interactive', 'complete'].includes(current.ready))
    )
      return true;
    await new Promise(r => setTimeout(r, 150));
  }
  return false;
}
