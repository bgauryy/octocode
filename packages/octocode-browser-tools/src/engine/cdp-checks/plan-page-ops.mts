// Page-level plan steps: navigation, DOM actions and waits, and element extraction.
// Each op takes the plan run state and the current step { step, index, timeout, row, target }.
import { createDomOperations } from './dom-operations-check.mjs';
import { stageSave } from './plan-save.mjs';
import { actionabilityReason } from './dom-failure.mjs';
import { exceptionMessage, waitCondition } from './plan-condition.mjs';
import { navigationEvents } from '../navigation-events.mjs';
import { errorMessage } from '../error-message.mjs';
import { setTimeout as sleep } from 'node:timers/promises';
import type { EventHandler } from '../cdp-connection.mjs';
import type { CdpEventParams } from '../cdp-types.mjs';
import type {
  PageCondition,
  PlanOp,
  PlanScope,
  PlanState,
  PlanStep,
  StepContext,
} from './plan-types.mjs';

/** What the extraction expression returns: rows plus the page it read them from. */
type ExtractedPage = { rows?: unknown; url?: unknown; title?: unknown };

async function goto(
  state: PlanState,
  { step, timeout, row, target }: StepContext
) {
  await target.send('Page.enable');
  const navigation = navigationEvents(target, 'commit');
  const remaining = () =>
    Math.max(0, Date.parse(row.startedAt) + timeout - Date.now());
  let condition;
  try {
    const nav = await target.send('Page.navigate', { url: step.url });
    if (nav.errorText) throw new Error(nav.errorText);
    if (!(await navigation.wait(nav, remaining())))
      throw Object.assign(
        new Error('Navigation did not commit within timeout'),
        { outcomeUncertain: true }
      );
    condition = await waitCondition(
      target,
      step.after || {},
      remaining(),
      state.log
    );
    row.condition = condition;
  } finally {
    navigation.dispose();
  }
  target.targetInfo = { ...target.targetInfo, url: condition.url };
}

const remainingStepMs = (startedAt: string, timeout: number) =>
  Math.max(0, Date.parse(startedAt) + timeout - Date.now() - 25);

// After a DOM step: act already verified its text, so only selector/url remain to wait for.
async function domCondition(
  state: PlanState,
  { step, timeout, row, target }: StepContext,
  after: PageCondition
) {
  const condition =
    step.op === 'act'
      ? Object.fromEntries(
          Object.entries(after).filter(([key]) => key !== 'text')
        )
      : after;
  return {
    ...(after.text ? { text: after.text, verified: true } : {}),
    ...(Object.keys(condition).length
      ? await waitCondition(
          target,
          condition,
          remainingStepMs(row.startedAt, timeout),
          state.log
        )
      : {}),
  };
}

async function waitForLoadState(
  target: PlanScope,
  loadState: 'load' | 'networkIdle',
  idleMs: number,
  timeoutMs: number,
  log: (line: string) => void
) {
  const started = Date.now();
  const inflight = new Set<string>();
  let lastNetworkActivity = Date.now();
  const onSent: EventHandler<CdpEventParams['Network.requestWillBeSent']> = ({
    requestId,
  }) => {
    inflight.add(requestId);
    lastNetworkActivity = Date.now();
  };
  const onDone: EventHandler<{ requestId: string }> = ({ requestId }) => {
    inflight.delete(requestId);
    lastNetworkActivity = Date.now();
  };
  if (loadState === 'networkIdle') {
    target.on('Network.requestWillBeSent', onSent);
    target.on('Network.loadingFinished', onDone);
    target.on('Network.loadingFailed', onDone);
    await target.send('Network.enable').catch(() => {});
  }
  try {
    let nextProgress = 1000;
    for (;;) {
      const readyRes = await target
        .send<string>('Runtime.evaluate', {
          expression: 'document.readyState',
          returnByValue: true,
        })
        .catch(() => undefined);
      const ready = readyRes?.result?.value === 'complete';
      const quietMs = Date.now() - lastNetworkActivity;
      if (
        ready &&
        (loadState === 'load' || (inflight.size === 0 && quietMs >= idleMs))
      ) {
        return;
      }
      const elapsed = Date.now() - started;
      if (elapsed >= timeoutMs) {
        throw new Error(
          loadState === 'networkIdle'
            ? `Load state "networkIdle" timed out after ${timeoutMs}ms (${inflight.size} pending requests)`
            : `Load state "load" timed out after ${timeoutMs}ms`
        );
      }
      if (elapsed >= nextProgress) {
        log(
          `[PROGRESS] waiting loadState=${loadState} pending=${inflight.size} elapsedMs=${elapsed}`
        );
        nextProgress += 1000;
      }
      await sleep(Math.min(50, timeoutMs - elapsed));
    }
  } finally {
    if (loadState === 'networkIdle') {
      target.off('Network.requestWillBeSent', onSent);
      target.off('Network.loadingFinished', onDone);
      target.off('Network.loadingFailed', onDone);
    }
  }
}

async function waitForExpression(
  target: PlanScope,
  expression: string,
  timeoutMs: number,
  log: (line: string) => void
): Promise<unknown> {
  const started = Date.now();
  let nextProgress = 1000;
  do {
    try {
      const evaluated = await target.send('Runtime.evaluate', {
        expression,
        returnByValue: true,
        awaitPromise: true,
      });
      if (evaluated.exceptionDetails) {
        throw new Error(exceptionMessage(evaluated.exceptionDetails));
      }
      const val = evaluated.result?.value;
      if (val) return val;
    } catch (error) {
      if (
        !/context.*destroyed|Cannot find context|Inspected target navigated/i.test(
          errorMessage(error)
        )
      )
        throw error;
    }
    const elapsed = Date.now() - started;
    if (elapsed >= nextProgress) {
      log(`[PROGRESS] waiting expression elapsedMs=${elapsed}`);
      nextProgress += 1000;
    }
    const pause = Math.min(100, timeoutMs - (Date.now() - started));
    if (pause <= 0) break;
    await sleep(pause);
  } while (Date.now() - started < timeoutMs);
  throw new Error(`Expression condition timed out: ${expression}`);
}

async function waitStep(state: PlanState, current: StepContext) {
  const { step, timeout, row, target } = current;
  const hasDomTarget = Boolean(
    step.ref ||
    step.selector ||
    step.role ||
    step.name ||
    step.value !== undefined
  );
  const mergedAfter: PageCondition = {
    ...step.after,
    ...(step.text ? { text: step.text } : {}),
    ...(step.url ? { url: step.url } : {}),
  };
  if (hasDomTarget) {
    await domStep(state, {
      ...current,
      step: {
        ...step,
        after: Object.keys(mergedAfter).length ? mergedAfter : undefined,
      },
    });
  } else if (Object.keys(mergedAfter).length) {
    row.condition = await waitCondition(
      target,
      mergedAfter,
      remainingStepMs(row.startedAt, timeout),
      state.log
    );
    if (row.condition.url && !target.targetInfo.frameId) {
      row.source = { ...row.source, url: row.condition.url };
      target.targetInfo = { ...target.targetInfo, url: row.condition.url };
    }
  }
  if (step.loadState) {
    await waitForLoadState(
      target,
      step.loadState,
      step.idleMs ?? 500,
      remainingStepMs(row.startedAt, timeout),
      state.log
    );
    row.data = { ...row.data, loadState: step.loadState };
  }
  if (step.expression) {
    const result = await waitForExpression(
      target,
      step.expression,
      remainingStepMs(row.startedAt, timeout),
      state.log
    );
    row.data = { ...row.data, result };
  }
  if (step.ms && step.ms > 0) {
    await sleep(step.ms);
    row.data = { ...row.data, waitedMs: step.ms };
  }
}

async function domStep(state: PlanState, current: StepContext) {
  const { step, index, timeout, row, target } = current;
  const { plan } = state;
  const act = step.op === 'act';
  const operation = createDomOperations({
    steps: [{ ...step, action: act ? step.action : 'wait' }],
    waitMs: timeout,
    // The step began at row.startedAt: a wait ends a little before there + timeout, so WAIT_TIMEOUT
    // and the diagnostics that follow it (auth handoff) are reported before the step deadline.
    deadlineAt:
      Date.parse(row.startedAt) +
      timeout -
      Math.min(1000, Math.floor(timeout / 3)),
    settleMs: plan.settleMs ?? 0,
    waitText: act ? (step.after?.text ?? '') : '',
    afterAwaited: act && Boolean(step.after?.selector || step.after?.url),
    traceEvents: plan.traceEvents ?? false,
    dialog: plan.dialog,
    literalWaitText: true,
    diff: false,
    artifactName: `dom-step-${index + 1}.json`,
  });
  const result = await operation.run(target).catch((error: unknown) => {
    if (error instanceof Error && 'domObservation' in error)
      row.artifact = state.cdp.saveArtifact(
        `dom-step-${index + 1}.json`,
        error.domObservation
      ).file;
    throw error;
  });
  row.artifact = result.artifactPath;
  if (!result.ok) {
    const details = result.results.at(-1)?.details;
    const message =
      details?.error ||
      (details?.operation === 'blocked-by-actionability'
        ? `${actionabilityReason(details)}. Inspect the blocker and refresh the target before retrying.`
        : 'DOM action or wait failed; action will not be repeated');
    throw Object.assign(new Error(message), {
      outcomeUncertain: details?.outcomeUncertain === true,
    });
  }
  const last = result.results.at(-1);
  const healed = last?.details?.healed;
  if (healed) row.healed = healed;
  const { dialog, popup } = last?.details?.effects ?? {};
  if (dialog) row.dialog = dialog;
  if (popup) row.popup = popup;
  if (last?.details?.preview) {
    row.preview = last.details.preview;
    row.done = last.details.done;
  }
  if (step.after)
    row.condition = await domCondition(state, current, step.after);
  const reachedUrl =
    row.condition?.url ??
    (typeof result.results.at(-1)?.details?.location === 'string'
      ? result.results.at(-1)?.details?.location
      : undefined);
  if (reachedUrl) {
    row.source = { ...row.source, url: reachedUrl };
    target.targetInfo = { ...target.targetInfo, url: reachedUrl };
  }
}

const extractExpression = (step: PlanStep) => `(() => {
            const fields = ${JSON.stringify(step.fields || ['text', 'href'])};
            const rows = [...document.querySelectorAll(${JSON.stringify(step.selector)})].map(el => Object.fromEntries(fields.map(field => [field,
              field === 'text' ? el.innerText || el.textContent || ''
                : field === 'html' ? el.innerHTML
                : field === 'href' ? el.href || el.getAttribute('href') || null
                : field === 'src' ? el.src || el.getAttribute('src') || null
                : field === 'value' ? el.value ?? el.getAttribute('value') ?? null
                : field === 'role' ? el.getAttribute('role')
                : field === 'name' ? el.getAttribute('aria-label') || el.getAttribute('name') || null
                : el.getAttribute(field)])));
            return {rows, url: location.href, title: document.title};
          })()`;

function extractedRows(
  { step, row, target }: StepContext,
  value: ExtractedPage | unknown[] | undefined
) {
  const page = Array.isArray(value) ? undefined : value;
  const rows = Array.isArray(value) ? value : page?.rows;
  if (typeof page?.url === 'string') {
    row.source = { ...row.source, url: page.url, title: page.title };
    target.targetInfo = { ...target.targetInfo, url: page.url };
  }
  if (!Array.isArray(rows)) throw new Error('Extraction returned no rows');
  if (!rows.length) {
    if (step.allowEmpty === false)
      throw new Error('Extraction matched zero elements (allowEmpty is false)');
    row.note = `No element matched ${step.selector}; the step returned an empty result`;
  }
  return rows;
}

async function extract(state: PlanState, current: StepContext) {
  const { step, index, timeout, row, target } = current;
  if (step.after)
    row.condition = await waitCondition(
      target,
      step.after,
      remainingStepMs(row.startedAt, timeout),
      state.log
    );
  const evaluated = await target.send<ExtractedPage | unknown[]>(
    'Runtime.evaluate',
    {
      returnByValue: true,
      expression: extractExpression(step),
    }
  );
  if (evaluated.exceptionDetails) {
    row.artifact = state.cdp.saveArtifact(
      `extract-error-${index + 1}.json`,
      evaluated
    ).file;
    throw new Error(exceptionMessage(evaluated.exceptionDetails));
  }
  const rows = extractedRows(current, evaluated.result?.value);
  row.count = rows.length;
  row.artifact = state.cdp.saveArtifact(`extract-${index + 1}.json`, rows).file;
  stageSave(current, rows);
}

export const pageOps: Record<string, PlanOp> = {
  goto,
  act: domStep,
  wait: waitStep,
  extract,
};
