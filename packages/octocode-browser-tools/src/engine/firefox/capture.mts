// Evidence captures on a Firefox page: snapshot (eN refs), screenshot and PDF, saved as files.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { SNAPSHOT } from './page-scripts.mjs';
import { fromRemote, type FfPage } from './page.mjs';
import { saveRefs, type RefRow } from './refs.mjs';
import { resolveTarget } from './dom.mjs';

export type CaptureEnv = {
  outputDir: string;
  port: string;
  workspace: string;
  /** The first capture of a kind lands in the run folder; later ones in step-<n>/. */
  used: Set<string>;
  log: (line: string) => void;
};

const SNAPSHOT_OPTIONS = ['SNAPSHOT_MAX', 'SNAPSHOT_PAGE', 'SNAPSHOT_URLS'];
const SCREENSHOT_OPTIONS = [
  'SHOT_FULL',
  'SHOT_SELECTOR',
  'SHOT_FORMAT',
  'SHOT_QUALITY',
];
const PDF_OPTIONS = ['PDF_LANDSCAPE', 'PDF_PRINT_BACKGROUND', 'PDF_SCALE'];

/** Refuses recipe options Firefox cannot honour, naming the ones it can. */
export function checkOptions(
  kind: 'snapshot' | 'screenshot' | 'pdf',
  options: Record<string, unknown> | undefined
) {
  const allowed =
    kind === 'snapshot'
      ? SNAPSHOT_OPTIONS
      : kind === 'screenshot'
        ? SCREENSHOT_OPTIONS
        : PDF_OPTIONS;
  for (const key of Object.keys(options ?? {}))
    if (!allowed.includes(key))
      throw new Error(
        `${kind} option ${key} needs Chrome; on Firefox ${kind} accepts ${allowed.join(', ')}`
      );
}

const flag = (value: unknown) =>
  value === true || value === '1' || value === 1 || value === 'true';

function destination(
  env: CaptureEnv,
  kind: string,
  step: number,
  name: string
) {
  let dir = env.outputDir;
  if (env.used.has(kind)) {
    dir = join(env.outputDir, `step-${step}`);
    mkdirSync(dir, { recursive: true, mode: 0o700 });
  }
  env.used.add(kind);
  return join(dir, name);
}

const clip = (text: string, n: number) =>
  text.length > n ? `${text.slice(0, n - 1)}…` : text;

/** Takes a snapshot: lists interactive and named elements as e1..eN and remembers their shared ids for act by ref. */
export async function snapshot(
  page: FfPage,
  env: CaptureEnv,
  step: number,
  options: Record<string, unknown> = {}
) {
  checkOptions('snapshot', options);
  const max = Math.min(300, Math.max(1, Number(options.SNAPSHOT_MAX ?? 60)));
  const pageNo = Math.max(1, Number(options.SNAPSHOT_PAGE ?? 1));
  const raw = await page.call(SNAPSHOT, {
    urls: flag(options.SNAPSHOT_URLS),
  });
  const value = fromRemote(raw) as {
    rows: {
      el: { sharedId: string };
      role: string;
      name: string;
      tag: string;
      href: string | null;
      state: string[];
    }[];
    title: string;
    url: string;
  };
  const refs: Record<string, RefRow> = {};
  const rows = value.rows.map((row, i) => {
    const ref = `e${i + 1}`;
    refs[ref] = {
      sharedId: row.el.sharedId,
      role: row.role,
      name: row.name,
      tag: row.tag,
    };
    return {
      ref,
      role: row.role,
      name: row.name,
      tag: row.tag,
      href: row.href ?? undefined,
      state: row.state,
    };
  });
  saveRefs(env.workspace, env.port, {
    context: page.context,
    url: value.url,
    refs,
  });
  const pages = Math.max(1, Math.ceil(rows.length / max));
  const first = (pageNo - 1) * max;
  const shown = rows.slice(first, first + max);
  env.log(`[PAGE] "${clip(value.title, 120)}" ${value.url}`);
  env.log(
    `[METRIC] SNAPSHOT refs=${rows.length}${shown.length ? ` showing=e${first + 1}-e${first + shown.length}` : ''} page=${pageNo}/${pages} engine=firefox`
  );
  for (const row of shown) {
    const name = row.name ? ` "${row.name}"` : '';
    const state = row.state.length ? ` [${row.state.join(' ')}]` : '';
    const href = row.href ? ` → ${row.href}` : '';
    env.log(`[SNAPSHOT] [${row.ref}] ${row.role}${name}${state}${href}`);
  }
  const file = destination(env, 'snapshot', step, 'page-snapshot.json');
  writeFileSync(
    file,
    `${JSON.stringify({ title: value.title, url: value.url, engine: 'firefox', refs: rows }, null, 2)}\n`,
    {
      mode: 0o600,
    }
  );
  env.log(`[ARTIFACT] PAGE_SNAPSHOT ${file}`);
  return { file, refs: rows.length };
}

/** Saves a screenshot of the viewport, the whole page or one element. */
export async function screenshot(
  page: FfPage,
  env: CaptureEnv,
  step: number,
  options: Record<string, unknown> = {},
  refs?: Parameters<typeof resolveTarget>[2]
) {
  checkOptions('screenshot', options);
  const jpeg = options.SHOT_FORMAT !== 'png';
  const quality =
    Math.max(30, Math.min(95, Number(options.SHOT_QUALITY ?? 70))) / 100;
  const params: Record<string, unknown> = {
    format: jpeg ? { type: 'image/jpeg', quality } : { type: 'image/png' },
  };
  if (flag(options.SHOT_FULL)) params.origin = 'document';
  if (typeof options.SHOT_SELECTOR === 'string' && options.SHOT_SELECTOR) {
    const { node } = await resolveTarget(
      page,
      { selector: options.SHOT_SELECTOR },
      refs,
      'focus'
    );
    params.clip = { type: 'element', element: { sharedId: node.sharedId } };
  }
  const reply = (await page.raw(
    'browsingContext.captureScreenshot',
    params
  )) as { data: string };
  const file = destination(
    env,
    'screenshot',
    step,
    `page-screenshot.${jpeg ? 'jpg' : 'png'}`
  );
  const bytes = Buffer.from(reply.data, 'base64');
  writeFileSync(file, bytes, { mode: 0o600 });
  env.log(`[ARTIFACT] PAGE_SCREENSHOT ${file}`);
  env.log(`[METRIC] SCREENSHOT bytes=${bytes.length}`);
  return { file, bytes: bytes.length };
}

/** Saves the page as a PDF (browsingContext.print). */
export async function pdf(
  page: FfPage,
  env: CaptureEnv,
  step: number,
  options: Record<string, unknown> = {}
) {
  checkOptions('pdf', options);
  const params: Record<string, unknown> = {
    background: flag(options.PDF_PRINT_BACKGROUND),
    orientation: flag(options.PDF_LANDSCAPE) ? 'landscape' : 'portrait',
  };
  if (options.PDF_SCALE !== undefined) params.scale = Number(options.PDF_SCALE);
  const reply = (await page.raw('browsingContext.print', params)) as {
    data: string;
  };
  const file = destination(env, 'pdf', step, 'page.pdf');
  const bytes = Buffer.from(reply.data, 'base64');
  writeFileSync(file, bytes, { mode: 0o600 });
  env.log(`[ARTIFACT] PAGE_PDF ${file}`);
  env.log(`[METRIC] PDF bytes=${bytes.length}`);
  return { file, bytes: bytes.length };
}
