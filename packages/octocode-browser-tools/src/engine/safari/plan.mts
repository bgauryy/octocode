// `run` on a Safari page: validated steps in order, one row per step, stop at the first failing step.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { errorMessage } from '../error-message.mjs';
import {
  performAct,
  hasTarget,
  type ActStep,
  type TargetSpec,
} from './dom.mjs';
import { waitFor, type Condition } from './conditions.mjs';
import { pdf, screenshot, snapshot, type CaptureEnv } from './capture.mjs';
import { EXTRACT } from './page-scripts.mjs';
import { SfPage } from './page.mjs';
import { loadRefs } from './refs.mjs';
import { urlRefusal } from './refusal.mjs';
import type { WebDriverSession } from './webdriver.mjs';

type Step = Record<string, unknown> & {
  op: string;
  timeoutMs?: number;
  optional?: boolean | 'break';
  after?: Condition;
};
export type SfPlan = { steps: Step[]; waitMs?: number; settleMs?: number };
type Row = {
  index: number;
  op: string;
  status: string;
  optional?: boolean;
  startedAt: string;
  finishedAt?: string;
  error?: string;
  artifact?: string;
  count?: number;
  note?: string;
  data?: Record<string, unknown>;
  dialog?: unknown;
  healed?: unknown;
  preview?: unknown;
  done?: unknown;
  condition?: Record<string, unknown>;
  source?: Record<string, unknown>;
  targetId?: string;
};
type Failure = { step?: number; error: string; outcomeUncertain?: boolean };

export type PlanContext = {
  wd: WebDriverSession;
  context: string;
  workspace: string;
  port: string;
  outputDir: string;
  log: (line: string) => void;
};

const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/** Saves a JSON result as a new file in the run folder and announces it like Chrome's artifacts. */
function saveArtifact(ctx: PlanContext, name: string, data: unknown) {
  const file = join(ctx.outputDir, name);
  writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`, {
    mode: 0o600,
    flag: 'wx',
  });
  ctx.log(`[ARTIFACT] ${name} ${file}`);
  return file;
}

const targetOf = (step: Step): TargetSpec => ({
  ref: step.ref as string | undefined,
  selector: step.selector as string | undefined,
  role: step.role as string | undefined,
  name: step.name as string | undefined,
  nth: step.nth as number | undefined,
  exact: step.exact as boolean | undefined,
});

async function runStep(
  ctx: PlanContext,
  page: SfPage,
  step: Step,
  index: number,
  row: Row,
  env: CaptureEnv
) {
  const refs = () => loadRefs(ctx.workspace, ctx.port);
  const afterCondition = async () => {
    if (!step.after) return;
    await waitFor(page, step.after, refs());
    const url = String(await page.evaluate('location.href'));
    row.condition = { ...step.after, ...(step.after.url ? { url } : {}) };
  };
  switch (step.op) {
    case 'goto': {
      const refused = urlRefusal(String(step.url), 'goto');
      if (refused) throw new Error(refused);
      await page.navigate(String(step.url));
      row.source = {
        ...row.source,
        url: String(await page.evaluate('location.href')),
      };
      return afterCondition();
    }
    case 'reload':
      await page.reload();
      return afterCondition();
    case 'history':
      await page.traverse(step.direction === 'back' ? -1 : 1);
      await waitFor(page, { loadState: 'load' }, undefined);
      return afterCondition();
    case 'act': {
      const { dialog, healed, preview, done, ...data } = await performAct(
        page,
        step as unknown as ActStep,
        refs()
      );
      // The reader of a run result looks for these on the row itself.
      if (dialog) row.dialog = dialog;
      if (healed) row.healed = healed;
      if (preview) {
        row.preview = preview;
        row.done = done;
      }
      row.data = data;
      return afterCondition();
    }
    case 'wait': {
      if (typeof step.ms === 'number')
        await sleep(Math.min(step.ms, page.remaining()));
      const target = targetOf(step);
      const condition: Condition = {
        text: step.text as string | undefined,
        url: step.url as string | undefined,
        expression: step.expression as string | undefined,
        loadState: step.loadState as string | undefined,
        value: step.value as string | undefined,
        ...(hasTarget(target) ? { target } : {}),
      };
      const hasCondition = Object.values(condition).some(v => v !== undefined);
      if (hasCondition) await waitFor(page, condition, refs());
      else if (typeof step.ms !== 'number')
        throw new Error('wait needs ms or a condition');
      return afterCondition();
    }
    case 'extract': {
      await afterCondition();
      const fields = (step.fields as string[] | undefined) ?? ['text', 'href'];
      const value = (await page.call('EXTRACT', EXTRACT, {
        selector: step.selector,
        fields,
      })) as {
        rows: unknown[];
        url: string;
        title: string;
      };
      row.source = { ...row.source, url: value.url, title: value.title };
      if (!value.rows.length) {
        if (step.allowEmpty === false)
          throw new Error(
            'Extraction matched zero elements (allowEmpty is false)'
          );
        row.note = `No element matched ${String(step.selector)}; the step returned an empty result`;
      }
      row.count = value.rows.length;
      row.artifact = saveArtifact(ctx, `extract-${index + 1}.json`, value.rows);
      if (typeof step.save === 'string')
        saveArtifact(ctx, step.save, value.rows);
      return undefined;
    }
    case 'evaluate': {
      await afterCondition();
      const result = await page.evaluate(
        String(step.expression),
        step.awaitPromise !== false
      );
      row.data = { result };
      if (typeof step.save === 'string') saveArtifact(ctx, step.save, result);
      return undefined;
    }
    case 'snapshot': {
      const out = await snapshot(
        page,
        env,
        index + 1,
        step.options as Record<string, unknown> | undefined
      );
      row.artifact = out.file;
      row.count = out.refs;
      return undefined;
    }
    case 'screenshot': {
      const out = await screenshot(
        page,
        env,
        index + 1,
        step.options as Record<string, unknown> | undefined,
        refs()
      );
      row.artifact = out.file;
      return undefined;
    }
    case 'pdf': {
      const out = await pdf(
        page,
        env,
        index + 1,
        step.options as Record<string, unknown> | undefined
      );
      row.artifact = out.file;
      return undefined;
    }
    default:
      throw new Error(`Unsupported op ${step.op}`);
  }
}

/** Runs the plan; returns the process exit code (0 when every non-optional step completed). */
export async function runPlan(ctx: PlanContext, plan: SfPlan): Promise<number> {
  const started = Date.now();
  const rows: Row[] = [];
  const failedOptional: Failure[] = [];
  const env: CaptureEnv = {
    outputDir: ctx.outputDir,
    port: ctx.port,
    workspace: ctx.workspace,
    used: new Set(),
    log: ctx.log,
  };
  let failure: Failure | undefined;
  for (const [index, step] of plan.steps.entries()) {
    const minMs = typeof step.ms === 'number' ? step.ms + 4000 : 0;
    const timeout = step.timeoutMs ?? Math.max(plan.waitMs ?? 8000, minMs);
    const row: Row = {
      index: index + 1,
      op: step.op,
      status: 'running',
      ...(step.optional ? { optional: true } : {}),
      startedAt: new Date().toISOString(),
      targetId: ctx.context,
    };
    rows.push(row);
    const deadline = Date.now() + timeout;
    const page = new SfPage(ctx.wd, ctx.context, () => deadline);
    ctx.log(
      `[PROGRESS] BROWSER step=${index + 1}/${plan.steps.length} op=${step.op}`
    );
    try {
      row.source = {
        selectedUrl: String(
          await page.evaluate('location.href').catch(() => '')
        ),
      };
      await runStep(ctx, page, step, index, row, env);
      row.status = 'complete';
      if (plan.settleMs) await sleep(plan.settleMs);
    } catch (error) {
      row.status = 'failed';
      row.error = errorMessage(error);
      const failed: Failure = {
        step: index + 1,
        error: row.error,
        ...(/timed out/i.test(row.error) ? { outcomeUncertain: true } : {}),
      };
      if (!step.optional) {
        failure = failed;
        break;
      }
      failedOptional.push(failed);
      if (step.optional === 'break') break;
    } finally {
      row.finishedAt = new Date().toISOString();
      row.source = { ...row.source, capturedAt: row.finishedAt };
    }
  }
  const result = {
    ok: !failure,
    failure,
    elapsedMs: Date.now() - started,
    requestedSteps: plan.steps.length,
    completedSteps: rows.filter(r => r.status === 'complete').length,
    failedOptionalSteps: failedOptional,
    steps: rows,
    engine: 'safari',
    coverage: {
      executedSteps: rows.length,
      unvisitedSteps: plan.steps.length - rows.length,
      boundary:
        'the selected Safari tab during this plan; no site-wide coverage',
    },
    eventCoverage: [],
  };
  saveArtifact(ctx, 'browser-result.json', result);
  for (const skipped of failedOptional)
    ctx.log(`[FINDING] BROWSER_OPTIONAL_FAILED ${JSON.stringify(skipped)}`);
  if (failure) {
    ctx.log(`[FINDING] BROWSER_STOPPED ${JSON.stringify(failure)}`);
    return 1;
  }
  ctx.log(
    `[METRIC] BROWSER completed=${result.completedSteps}/${result.requestedSteps} failedOptional=${failedOptional.length} elapsedMs=${result.elapsedMs}`
  );
  return 0;
}
