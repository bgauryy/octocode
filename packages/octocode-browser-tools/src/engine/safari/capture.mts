// Evidence captures on a Safari page: snapshot (eN refs), screenshot and PDF, saved as files.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { FIND_CONTEXT, parseFind } from '../cdp-checks/snapshot-find.mjs';
import { resolveTarget } from './dom.mjs';
import { SNAPSHOT_VIEW } from './page-scripts.mjs';
import type { SfPage } from './page.mjs';
import { loadRefs, saveRefs, type RefRow, type RefsFile } from './refs.mjs';

export type CaptureEnv = {
  outputDir: string;
  port: string;
  workspace: string;
  /** The first capture of a kind lands in the run folder; later ones in step-<n>/. */
  used: Set<string>;
  log: (line: string) => void;
};

const SNAPSHOT_OPTIONS = [
  'SNAPSHOT_MAX',
  'SNAPSHOT_PAGE',
  'SNAPSHOT_URLS',
  'SNAPSHOT_FIND',
  'SNAPSHOT_DEPTH',
  'SNAPSHOT_TEXT',
  'SNAPSHOT_ROOT',
];
const SCREENSHOT_OPTIONS = ['SHOT_SELECTOR', 'SHOT_FORMAT'];
const PDF_OPTIONS = ['PDF_LANDSCAPE', 'PDF_PRINT_BACKGROUND', 'PDF_SCALE'];

/** Refuses recipe options Safari cannot honour, naming the ones it can. */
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
        `${kind} option ${key} needs Chrome; on Safari ${kind} accepts ${allowed.join(', ')}${kind === 'screenshot' ? ' (viewport or one element, PNG only)' : ''}`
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

type SnapshotRow = {
  el: { sharedId: string };
  role: string;
  name: string;
  tag: string;
  href: string | null;
  state: string[];
};

/** Takes a snapshot: lists interactive and named elements as e1..eN and remembers their element ids for act by ref. */
export async function snapshot(
  page: SfPage,
  env: CaptureEnv,
  step: number,
  options: Record<string, unknown> = {}
) {
  checkOptions('snapshot', options);
  const max = Math.min(300, Math.max(1, Number(options.SNAPSHOT_MAX ?? 60)));
  const pageNo = Math.max(1, Number(options.SNAPSHOT_PAGE ?? 1));
  const findQuery =
    typeof options.SNAPSHOT_FIND === 'string'
      ? options.SNAPSHOT_FIND.trim()
      : '';
  const matcher = findQuery ? parseFind(findQuery) : null;
  const rootOption =
    typeof options.SNAPSHOT_ROOT === 'string'
      ? options.SNAPSHOT_ROOT.trim()
      : '';
  let rootNode: { sharedId: string } | undefined;
  let rootCss: string | undefined;
  if (/^e\d+$/.test(rootOption)) {
    const previous: RefsFile | undefined = loadRefs(env.workspace, env.port);
    const row = previous?.refs[rootOption];
    if (!row)
      throw new Error(
        `SNAPSHOT_ROOT=${rootOption} is not in the last snapshot; take a snapshot first`
      );
    rootNode = { sharedId: row.sharedId };
  } else if (rootOption) rootCss = rootOption;
  const textChars = Math.max(
    0,
    Math.min(4000, Number(options.SNAPSHOT_TEXT ?? 0) || 0)
  );
  const value = (await page.call(
    'SNAPSHOT_VIEW',
    SNAPSHOT_VIEW,
    {
      urls: flag(options.SNAPSHOT_URLS),
      root: rootCss,
      depth: Number(options.SNAPSHOT_DEPTH ?? 0) || 0,
      text: textChars,
    },
    rootNode
  )) as {
    rows: SnapshotRow[];
    title: string;
    url: string;
    text: string | null;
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
  const first = (pageNo - 1) * max;
  env.log(`[PAGE] "${clip(value.title, 120)}" ${value.url}`);
  const formatRow = (row: (typeof rows)[number]) => {
    const name = row.name ? ` "${row.name}"` : '';
    const state = row.state.length ? ` [${row.state.join(' ')}]` : '';
    const href = row.href ? ` → ${row.href}` : '';
    return `[${row.ref}] ${row.role}${name}${state}${href}`;
  };
  let findMeta:
    | {
        query: string;
        total: number;
        rows: { ref: string; lines: string[] }[];
      }
    | undefined;
  if (matcher) {
    const matched: number[] = [];
    rows.forEach((row, idx) => {
      if (
        (row.role && matcher.test(row.role)) ||
        (row.name && matcher.test(row.name))
      )
        matched.push(idx);
    });
    const blocks = matched.map(at => {
      const lines: string[] = [];
      for (
        let k = Math.max(0, at - FIND_CONTEXT);
        k <= Math.min(rows.length - 1, at + FIND_CONTEXT);
        k++
      )
        lines.push(`${k === at ? '» ' : '  '}${formatRow(rows[k])}`);
      return { ref: rows[at].ref, lines };
    });
    findMeta = { query: findQuery, total: blocks.length, rows: blocks };
    const pages = Math.max(1, Math.ceil(blocks.length / max));
    const shown = blocks.slice(first, first + max);
    const span = shown.length
      ? ` showing=m${first + 1}-m${first + shown.length}`
      : ' showing=none';
    env.log(
      `[METRIC] SNAPSHOT refs=${rows.length}${span} page=${pageNo}/${pages} matches=${blocks.length} query=${matcher.label} engine=safari`
    );
    env.log(
      `[SNAPSHOT] [FIND] ${matcher.label}: ${blocks.length} match${blocks.length === 1 ? '' : 'es'} in ${rows.length} refs; page ${pageNo}/${pages}`
    );
    if (!blocks.length) env.log('[SNAPSHOT] [FIND] Nothing matched.');
    else
      shown.forEach((block, i) => {
        env.log(`[SNAPSHOT] [FIND] match ${first + i + 1}/${blocks.length}`);
        for (const line of block.lines) env.log(`[SNAPSHOT] ${line}`);
      });
  } else {
    const pages = Math.max(1, Math.ceil(rows.length / max));
    const shown = rows.slice(first, first + max);
    const span = shown.length
      ? ` showing=e${first + 1}-e${first + shown.length}`
      : ' showing=none';
    env.log(
      `[METRIC] SNAPSHOT refs=${rows.length}${span} page=${pageNo}/${pages} engine=safari`
    );
    for (const row of shown) env.log(`[SNAPSHOT] ${formatRow(row)}`);
  }
  if (value.text !== null && textChars > 0)
    env.log(
      `[SNAPSHOT] [TEXT] ${JSON.stringify(value.text.slice(0, textChars))}`
    );
  const file = destination(env, 'snapshot', step, 'page-snapshot.json');
  writeFileSync(
    file,
    `${JSON.stringify(
      {
        title: value.title,
        url: value.url,
        engine: 'safari',
        refs: rows,
        ...(findMeta ? { find: findMeta } : {}),
        ...(value.text !== null ? { text: value.text.slice(0, 200000) } : {}),
      },
      null,
      2
    )}\n`,
    { mode: 0o600 }
  );
  env.log(`[ARTIFACT] PAGE_SNAPSHOT ${file}`);
  return { file, refs: rows.length };
}

/** Saves a PNG screenshot of the viewport or one element (Safari WebDriver has no full-page capture). */
export async function screenshot(
  page: SfPage,
  env: CaptureEnv,
  step: number,
  options: Record<string, unknown> = {},
  refs?: Parameters<typeof resolveTarget>[2]
) {
  checkOptions('screenshot', options);
  if (options.SHOT_FORMAT !== undefined && options.SHOT_FORMAT !== 'png')
    throw new Error(
      `screenshot SHOT_FORMAT ${JSON.stringify(options.SHOT_FORMAT)} needs Chrome; Safari WebDriver returns PNG only`
    );
  let data: string;
  if (typeof options.SHOT_SELECTOR === 'string' && options.SHOT_SELECTOR) {
    const { node } = await resolveTarget(
      page,
      { selector: options.SHOT_SELECTOR },
      refs,
      'focus'
    );
    data = await page.wd.takeElementScreenshot(node.sharedId, page.remaining());
  } else data = await page.wd.takeScreenshot(page.remaining());
  const file = destination(env, 'screenshot', step, 'page-screenshot.png');
  const bytes = Buffer.from(data, 'base64');
  writeFileSync(file, bytes, { mode: 0o600 });
  env.log(`[ARTIFACT] PAGE_SCREENSHOT ${file}`);
  env.log(`[METRIC] SCREENSHOT bytes=${bytes.length}`);
  return { file, bytes: bytes.length };
}

/** Saves the page as a PDF (the WebDriver Print Page command). */
export async function pdf(
  page: SfPage,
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
  const data = await page.wd.printPage(params, page.remaining());
  const file = destination(env, 'pdf', step, 'page.pdf');
  const bytes = Buffer.from(data, 'base64');
  writeFileSync(file, bytes, { mode: 0o600 });
  env.log(`[ARTIFACT] PAGE_PDF ${file}`);
  env.log(`[METRIC] PDF bytes=${bytes.length}`);
  return { file, bytes: bytes.length };
}
