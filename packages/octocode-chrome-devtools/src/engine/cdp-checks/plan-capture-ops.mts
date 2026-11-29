// Plan steps that capture page evidence: the page snapshot and screenshot recipes, run on the
// step's own scope (target or session). The first capture uses the run folder; repeated captures
// write under step-<n>/ so earlier artifacts stay intact while target refs advance to the latest snapshot.
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { attachSaveArtifact } from '../cdp-runner-session.mjs';
import { run as snapshot } from './page-snapshot.mjs';
import { run as screenshot, tileFile } from './page-screenshot.mjs';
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
  recipe: typeof snapshot | typeof screenshot,
  target: Parameters<typeof snapshot>[0],
  options: unknown
) {
  const previous = process.exitCode;
  process.exitCode = undefined;
  try {
    await recipe(target, {
      ...process.env,
      ...(options === undefined ? {} : recipeEnv(CAPTURE_RECIPES[op], options)),
    });
    if (process.exitCode)
      throw new Error(`${op} did not finish: a wait or selector was not met`);
  } finally {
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

export const captureOps: Record<string, PlanOp> = {
  snapshot: snapshotStep,
  screenshot: screenshotStep,
};
