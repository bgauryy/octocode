// Plan steps that capture page evidence: the page snapshot and screenshot recipes, run on the
// step's own scope (target or session). The first capture uses the run folder; repeated captures
// write under step-<n>/ so earlier artifacts stay intact while target refs advance to the latest snapshot.
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { attachSaveArtifact } from '../cdp-runner-session.mjs';
import { run as snapshot } from './page-snapshot.mjs';
import { run as screenshot, tileFile } from './page-screenshot.mjs';
import { run as pdf } from './page-pdf-check.mjs';
import { CAPTURE_RECIPES, recipeEnv } from './recipe-options.mjs';
import type { PlanOp, PlanScope, PlanState } from './plan-types.mjs';

type Manifest = { complete?: boolean; tiles?: { file: string }[] };

function captureScope(
  state: PlanState,
  target: PlanScope,
  index: number,
  files: readonly string[]
): PlanScope {
  if (!files.some(name => existsSync(join(target.outputDir, name))))
    return target;
  const dir = join(target.outputDir, `step-${index + 1}`);
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const scoped = Object.assign(Object.create(target) as PlanScope, {
    outputDir: dir,
    skillScriptsDir:
      (target as { skillScriptsDir?: string }).skillScriptsDir ?? '',
  });
  return attachSaveArtifact(scoped, state.log);
}

// Options act as the standalone tool's do: the same variables, applied over this process's defaults.
// A recipe reports a failed wait or a missing element through the exit code; in a plan that fails the step.
async function runRecipe(
  op: string,
  recipe: (
    target: Parameters<typeof snapshot>[0],
    env?: NodeJS.ProcessEnv
  ) => Promise<void>,
  target: Parameters<typeof snapshot>[0],
  options: unknown
) {
  const previous = process.exitCode,
    prevEnv: Record<string, string | undefined> = {};
  const mapped =
    options === undefined ? {} : recipeEnv(CAPTURE_RECIPES[op], options);
  for (const key of Object.keys(mapped)) {
    prevEnv[key] = process.env[key];
    process.env[key] = mapped[key];
  }
  process.exitCode = undefined;
  try {
    await recipe(target, {
      ...process.env,
      ...mapped,
    });
    if (process.exitCode)
      throw new Error(`${op} did not finish: a wait or selector was not met`);
  } finally {
    for (const [key, val] of Object.entries(prevEnv)) {
      if (val === undefined) delete process.env[key];
      else process.env[key] = val;
    }
    process.exitCode = previous;
  }
}

const snapshotStep: PlanOp = async (state, { step, index, row, target }) => {
  const scoped = captureScope(state, target, index, [
    'page-snapshot.json',
    'page-nodes.txt',
    'page-text.txt',
  ]);
  await runRecipe('snapshot', snapshot, scoped, step.options);
  row.artifact = join(scoped.outputDir, 'page-snapshot.json');
};

const screenshotStep: PlanOp = async (state, { step, index, row, target }) => {
  const scoped = captureScope(state, target, index, [
    'screenshot-manifest.json',
  ]);
  await runRecipe('screenshot', screenshot, scoped, step.options);
  const manifest: Manifest = JSON.parse(
    readFileSync(join(scoped.outputDir, 'screenshot-manifest.json'), 'utf8')
  );
  const first = manifest.tiles?.[0]?.file;
  if (!first) throw new Error('Screenshot produced no image');
  row.artifact = tileFile(first);
  row.count = manifest.tiles?.length;
};

const pdfStep: PlanOp = async (state, { step, index, row, target }) => {
  const scoped = captureScope(state, target, index, ['page.pdf']);
  await runRecipe('pdf', pdf, scoped, step.options);
  row.artifact = join(scoped.outputDir, 'page.pdf');
};

export const captureOps: Record<string, PlanOp> = {
  snapshot: snapshotStep,
  screenshot: screenshotStep,
  pdf: pdfStep,
};
