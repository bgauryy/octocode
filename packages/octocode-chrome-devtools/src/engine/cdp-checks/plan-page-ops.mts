// Page-level plan steps: navigation, DOM actions and waits, and element extraction.
// Each op takes the plan run state and the current step { step, index, timeout, row, target }.
import { createDomOperations } from './dom-operations-check.mjs';
import { stageSave } from './plan-save.mjs';
import { actionabilityReason } from './dom-failure.mjs';
import { exceptionMessage, waitCondition } from './plan-condition.mjs';
import { navigationEvents } from '../navigation-events.mjs';
import type {
  PageCondition,
  PlanOp,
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

async function domStep(state: PlanState, current: StepContext) {
  const { step, index, timeout, row, target } = current;
  const { plan } = state;
  const act = step.op === 'act';
  // A wait on its `after` condition alone (no element, no text value) has no DOM operation to run.
  if (
    step.op === 'wait' &&
    !(step.ref || step.selector || step.role || step.name || step.value) &&
    step.after
  ) {
    row.condition = await waitCondition(
      target,
      step.after,
      remainingStepMs(row.startedAt, timeout),
      state.log
    );
    if (row.condition.url && !target.targetInfo.frameId)
      target.targetInfo = { ...target.targetInfo, url: row.condition.url };
    return;
  }
  const operation = createDomOperations({
    steps: [{ ...step, action: act ? step.action : 'wait' }],
    waitMs: timeout,
    // The step began at row.startedAt: a wait ends there + timeout, so WAIT_TIMEOUT is reported before the step deadline.
    deadlineAt: Date.parse(row.startedAt) + timeout,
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
              field === 'text' ? el.innerText || el.textContent || '' : field === 'href' ? el.href || null : field === 'value' ? el.value ?? null : field === 'role' ? el.getAttribute('role') : el.getAttribute('aria-label') || el.getAttribute('name') || null])));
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
  const evaluated = await target.send('Runtime.evaluate', {
    returnByValue: true,
    expression: extractExpression(step),
  });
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
  wait: domStep,
  extract,
};
