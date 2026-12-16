// act parity beyond the plain DOM actions: upload (input.setFiles), preview (describe without acting) and
// cache (a remembered locator the step heals through when its own target no longer matches).
import { existsSync, statSync } from 'node:fs';
import { basename, isAbsolute, resolve } from 'node:path';
import {
  actionCachePath,
  isCacheLabel,
  readCacheEntry,
  writeCacheEntry,
} from '../action-cache.mjs';
import { hasTarget, performAct, resolveTarget, type ActStep } from './dom.mjs';
import { DESCRIBE_FOR_CACHE, PREVIEW } from './page-scripts.mjs';
import { FfPage } from './page.mjs';
import type { RefsFile } from './refs.mjs';

export type ActEnv = { workspace: string; log: (line: string) => void };
type Described = {
  selector: string;
  tag: string;
  role: string;
  name: string;
  origin: string;
};

/** The cache entry's two ways back to its element, tried in order: selector, then role + name. */
async function heal(
  page: FfPage,
  step: ActStep,
  cache: string,
  env: ActEnv
): Promise<{ step: ActStep; via: string } | undefined> {
  const origin = String(await page.evaluate('location.origin'));
  const entry = readCacheEntry(actionCachePath(), origin, cache, message =>
    env.log(`[WARN] ${message}`)
  );
  if (!entry) return undefined;
  const bare = { ...step, ref: undefined, nth: undefined };
  if (entry.selector) {
    const nodes = await page.locateCss(entry.selector).catch(() => []);
    if (nodes.length === 1)
      return {
        step: {
          ...bare,
          selector: entry.selector,
          role: undefined,
          name: undefined,
        },
        via: 'selector',
      };
  }
  if (entry.role && entry.name) {
    const nodes = await page
      .locateAccessible(entry.role, entry.name)
      .catch(() => []);
    if (nodes.length === 1)
      return {
        step: {
          ...bare,
          selector: undefined,
          role: entry.role,
          name: entry.name,
          exact: true,
        },
        via: 'role+name',
      };
  }
  return undefined;
}

const MISSING = /No element matched|is detached/;

type Located = Awaited<ReturnType<typeof resolveTarget>> & {
  step: ActStep;
  healed?: { cache: string; via: string };
};

/** The step's own target first (briefly), then the remembered locator. */
async function locate(
  page: FfPage,
  step: ActStep,
  refs: RefsFile | undefined,
  env: ActEnv
): Promise<Located> {
  const cache = step.cache;
  if (!cache)
    return { step, ...(await resolveTarget(page, step, refs, step.action)) };
  if (!isCacheLabel(cache))
    throw new Error(`Invalid cache label: ${JSON.stringify(cache)}`);
  if (hasTarget(step)) {
    // Polls share one cutoff so a missing selector leaves time for recovery.
    const cutoff = Math.min(page.deadline(), Date.now() + 1500);
    const quick = new FfPage(page.client, page.context, () => cutoff);
    try {
      return { step, ...(await resolveTarget(quick, step, refs, step.action)) };
    } catch (error) {
      if (!MISSING.test(String(error))) throw error;
    }
  }
  const healed = await heal(page, step, cache, env);
  if (!healed)
    throw new Error(
      `No remembered element for cache "${cache}" on this page matches a single element: give a target (role+name, selector or ref) once to record it`
    );
  if (hasTarget(step)) env.log(`[HEALED] cache=${cache} via=${healed.via}`);
  return {
    step: healed.step,
    healed: { cache, via: healed.via },
    ...(await resolveTarget(page, healed.step, refs, step.action)),
  };
}

function uploadFiles(step: ActStep, workspace: string): string[] {
  const files = String(step.value ?? '')
    .split('|')
    .map(f => f.trim())
    .filter(Boolean)
    .map(f => (isAbsolute(f) ? f : resolve(workspace, f)));
  if (!files.length)
    throw new Error('upload needs value: /abs/path[|/abs/path2]');
  for (const file of files)
    if (!existsSync(file) || !statSync(file).isFile())
      throw new Error(`upload file not found: ${file}`);
  return files;
}

/** act with upload, preview and cache support; plain actions go straight to performAct. */
export async function performActFull(
  page: FfPage,
  step: ActStep,
  refs: RefsFile | undefined,
  env: ActEnv
): Promise<Record<string, unknown>> {
  const { action } = step;
  const special = step.cache || step.preview || action === 'upload';
  if (!special) return { ...(await performAct(page, step, refs)) };
  if (!hasTarget(step) && !step.cache)
    throw new Error(`${action} needs ref, selector, role or name`);
  const found = await locate(page, step, refs, env);
  const described = (await page.callValue(
    DESCRIBE_FOR_CACHE,
    {},
    found.node
  )) as Described;
  const extra = found.healed ? { healed: found.healed } : {};
  if (step.preview) {
    const view = (await page.callValue(PREVIEW, {}, found.node)) as Record<
      string,
      unknown
    >;
    return {
      action,
      done: 'previewed',
      preview: { action, ...view },
      ...extra,
    };
  }
  let result: Record<string, unknown>;
  if (action === 'upload') {
    if (found.state.tag !== 'input' || found.state.inputType !== 'file')
      throw new Error(
        `upload needs an <input type=file>, got <${found.state.tag}>`
      );
    const files = uploadFiles(step, env.workspace);
    await page.raw('input.setFiles', {
      element: { sharedId: found.node.sharedId },
      files,
    });
    const names = (await page.callValue(
      `function(el) { return [...(el.files ?? [])].map(f => f.name); }`,
      {},
      found.node
    )) as string[];
    const want = files.map(f => basename(f));
    if (names.join('|') !== want.join('|'))
      throw new Error(
        `upload did not attach the files (input holds ${JSON.stringify(names)})`
      );
    result = { action, done: 'uploaded', files: names };
  } else {
    result = { ...(await performAct(page, found.step, refs)) };
  }
  if (step.cache && described.origin && described.origin !== 'null') {
    try {
      writeCacheEntry(
        actionCachePath(),
        described.origin,
        step.cache,
        {
          selector: described.selector,
          role: described.role,
          name:
            step.value !== undefined &&
            String(step.value) &&
            described.name.includes(String(step.value))
              ? ''
              : described.name,
          tag: described.tag,
        },
        undefined,
        undefined,
        message => env.log(`[WARN] ${message}`)
      );
    } catch (error) {
      env.log(
        `[FINDING] ACTION_CACHE_WRITE_FAILED ${error instanceof Error ? error.message : String(error)}`
      );
    }
  }
  return { ...result, ...extra };
}
