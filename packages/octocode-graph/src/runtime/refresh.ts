// Incremental refresh of an existing result directory after code edits: each built chunk's snapshot answers
// graphQuery `stale`, a fresh structureSearch listing names added and removed files, and only the chunks holding a
// change are rebuilt (graphBuild reuses unchanged snapshots). Every chunk is then stitched again; the LSP pass probes
// only functions an edit could change, carrying the previous answers of the rest (lsp.ts carriedProbes), and the file
// check and graph metrics run over the whole graph, with the same events a full run emits, so an open viewer changes
// in place. A package manifest added or removed changes the chunk plan: the
// whole root runs again. Stateless: everything comes from <out> and the repository.
import { writeGraph } from './lib/write-graph.ts';
import { runHeader } from './lib/run-output.ts';
import { randomUUID } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  linkSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  utimesSync,
} from 'node:fs';
import { basename, join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import { atomicTempPath, writeFileAtomicSync } from './out-lock.ts';
import { CHUNK_DATA } from './section.ts';
import { planBuild, selectedScopes } from './build-plan.ts';
import { effectiveExcludes, matchesExclude, pathDepth } from './exclude.ts';
import { PACKAGE_MANIFEST_SET } from './manifests.ts';
import { chunkFreshness } from './verify.ts';
import { engineRootFor, pool, prepareGraphRun, withEngineRoot } from './lib.ts';
import {
  buildChunk,
  defaults,
  finishRun,
  listSelection,
  manifestName,
  readEvents,
  reportTools,
  runPipeline,
  stitchPhase,
} from './pipeline.ts';
import type {
  LoggedRunEvent,
  LspPlan,
  Phase,
  PlanEvent,
  Publish,
  RunContext,
  RunHeaderEvent,
  SkeletonEvent,
} from './pipeline.ts';
import { chunkOf } from './stitch.ts';
import { readLinks } from './links.ts';
import { carriedProbes } from './lsp.ts';
import { recordRun } from './registry.ts';
import { RunCache, type CacheSettings } from './graph-cache.ts';
import type {
  Chunk,
  Emit,
  GraphData,
  RunOptions,
  SectionData,
} from './types.ts';
import { prefixOf } from '../ids.ts';

/** A chunk row as data.json or the `plan` event records it. */
type PlannedRow = Pick<
  Chunk,
  'id' | 'path' | 'files' | 'loose' | 'exclude' | 'package'
> & { built?: boolean };

/** Everything the last build left in <out>. */
interface RefreshState {
  D: GraphData;
  chunks: Chunk[];
  datas: Map<string, SectionData>;
  options: RunOptions;
  keep: (path: string) => boolean;
  files: string[];
}

/** What changed since the last build: the new listing, its added and removed files, the chunks holding a change. */
interface Changes {
  files: string[];
  added: string[];
  removed: string[];
  changed: Map<string, string[]>;
  manifestsChanged: boolean;
  editedFiles: string[];
  rebuilt?: string[];
}

/** The changes with the chunks to rebuild. */
type Targeted = Changes & { targets: Chunk[] };

const LISTING = 'listing.json';
const readJson = (file: string) => JSON.parse(readFileSync(file, 'utf8'));
const excludedBy = (patterns: readonly string[]) => (p: string) =>
  !matchesExclude(p, patterns);
const ids = (chunks: readonly Pick<Chunk, 'id'>[]) => chunks.map(c => c.id);

// A loose chunk excludes, by name, each child directory that holds another chunk (plan.ts planDir and refine),
// which data.json's chunk rows do not record.
function withExcludes(chunks: Chunk[]) {
  return chunks.map(c => {
    if (c.exclude || !c.loose) return { ...c };
    const prefix = prefixOf(c.path);
    const names = new Set(
      chunks
        .filter(o => o !== c && o.path !== '.' && o.path.startsWith(prefix))
        .map(o => o.path.slice(prefix.length).split('/')[0])
    );
    return { ...c, exclude: [...names] };
  });
}

// The listing data.json was built from: the last refresh's listing, else the run's structureSearch skeleton pages.
function previousListing(
  out: string,
  events: LoggedRunEvent[],
  keep: (path: string) => boolean
): string[] {
  if (existsSync(join(out, LISTING))) return readJson(join(out, LISTING));
  const start = events.findLastIndex(e => e.type === 'run');
  const pages = events
    .slice(Math.max(0, start))
    .filter((e): e is LoggedRunEvent & SkeletonEvent => e.type === 'skeleton');
  return [...new Set(pages.flatMap(e => e.files))]
    .filter(p => !p.startsWith('..'))
    .filter(keep);
}

// Everything the last build left in <out>: the whole graph, its chunks with their own data, the listing, the options.
function loadResult(
  out: string,
  opts: Partial<RunOptions>,
  events?: LoggedRunEvent[]
): RefreshState {
  if (!existsSync(join(out, 'data.json')))
    throw new Error(
      `no data.json in ${out}: build the result before refreshing it`
    );
  const D: GraphData = readJson(join(out, 'data.json'));
  const { plan, ...state } = savedPlan(out, D, opts, events);
  const datas = new Map<string, SectionData>();
  for (const c of plan.filter(x => x.built !== false)) {
    const file = join(out, 'chunks', c.id, CHUNK_DATA);
    if (existsSync(file))
      datas.set(
        c.id,
        JSON.parse(gunzipSync(readFileSync(file)).toString('utf8'))
      );
  }
  return { D, datas, ...state };
}

// Shared inventory and scope. Read-only checks need no decompressed chunk exports.
function savedPlan(
  out: string,
  D: GraphData,
  opts: Partial<RunOptions>,
  events = existsSync(join(out, 'events.jsonl'))
    ? readEvents(out, { rows: false })
    : []
) {
  const run = events.findLast(
    (e): e is LoggedRunEvent & RunHeaderEvent => e.type === 'run'
  );
  const options: RunOptions = { ...defaults(), ...run?.options, ...opts };
  const plan: PlannedRow[] =
    D.chunks ??
    events.findLast((e): e is LoggedRunEvent & PlanEvent => e.type === 'plan')
      ?.chunks ??
    [];
  const chunks = withExcludes(
    plan.map(({ id, path, files, loose, exclude, package: pkg }) => ({
      id,
      path,
      files,
      loose,
      exclude,
      package: pkg,
    }))
  );
  const excludeKeep = excludedBy(effectiveExcludes(options));
  const keep = (p: string) =>
    excludeKeep(p) &&
    (options.maxDepth === undefined || pathDepth(p) <= options.maxDepth);
  return {
    plan,
    chunks,
    options,
    keep,
    files: previousListing(out, events, keep),
  };
}

type CheckState = Omit<RefreshState, 'D' | 'datas'> & {
  datas: Parameters<typeof chunkFreshness>[1];
};

// Which chunks hold a change: their snapshot's stale files, plus listed files added or removed inside them.
async function detect(
  state: CheckState,
  {
    root,
    emit,
    jobs,
    graphBatch,
    extensions,
    signal,
  }: {
    root: string;
    emit: Emit;
    jobs: number;
    graphBatch: number;
    extensions: ReadonlySet<string>;
    signal?: AbortSignal;
  }
): Promise<Changes> {
  // The listing's own pages stay out of the stream; a fallback note still reaches the viewer.
  const files = (
    await listSelection(
      root,
      e => {
        if (e.type !== 'skeleton') emit(e);
      },
      state.options,
      extensions,
      signal
    )
  ).filter(state.keep);
  const before = new Set(state.files),
    now = new Set(files);
  const added = files.filter(p => !before.has(p)),
    removed = state.files.filter(p => !now.has(p));
  const built = state.chunks.filter(c => state.datas.has(c.id));
  const stale = await chunkFreshness(built, state.datas, {
    jobs,
    graphBatch,
    signal,
  });
  const changed = new Map<string, string[]>();
  const mark = (c: Chunk | null, file?: string) => {
    if (!c) return;
    const paths = changed.get(c.id) ?? [];
    if (file) paths.push(file);
    changed.set(c.id, paths);
  };
  built.forEach(c => {
    // chunkFreshness answers every built chunk.
    const { files: staleFiles, reason } = stale.get(c.id)!;
    for (const s of staleFiles) mark(c, s.file);
    if (reason) {
      mark(c);
      emit({
        type: 'note',
        level: 'warn',
        text: `refresh: ${c.path} is rebuilt: ${reason}`,
      });
    }
  });
  // Without its saved section there is no native snapshot to check for edits.
  for (const c of state.chunks) if (!state.datas.has(c.id)) mark(c);
  const changes = new Set([...added, ...removed]);
  for (const p of changes) mark(chunkOf(p, state.chunks), p);
  const manifestsChanged = [...changes].some(p =>
    PACKAGE_MANIFEST_SET.has(basename(p))
  );
  const editedFiles = [...new Set([...changed.values()].flat())].filter(
    p => !changes.has(p)
  );
  return { files, added, removed, changed, manifestsChanged, editedFiles };
}

// Files the viewer drops before a chunk's rows arrive again: its graph files, and its listed files that are gone.
function resetFiles(c: Chunk, state: RefreshState, removed: string[]) {
  const data = state.datas.get(c.id);
  const own = (data?.files ?? []).map(f => prefixOf(c.path) + f.id);
  return [
    ...new Set([
      ...own,
      ...removed.filter(p => chunkOf(p, state.chunks) === c),
    ]),
  ];
}

/** The chunks built so far and the progress count, shared by every build of one rebuild. */
interface RebuildProgress {
  built: string[];
  count: { done: number; total: number };
}

// Chunks rebuilt as runPipeline builds them; parts of a chunk refined on scopeTooBroad are built in turn.
// Resolves to the ids of the chunks built (a refined chunk's parts in its place).
async function rebuild(targets: Chunk[], ctx: RunContext) {
  ctx.signal?.throwIfAborted();
  for (const c of targets) ctx.datas.delete(c.id);
  const built: string[] = [];
  const count = { done: 0, total: targets.length };
  let queue = targets;
  while (queue.length) {
    ctx.signal?.throwIfAborted();
    const parts = await pool(
      queue,
      ctx.opts.ingestJobs,
      c => buildOne(c, ctx, { built, count }),
      ctx.signal
    );
    queue = parts.flat();
  }
  return built;
}

async function buildOne(
  c: Chunk,
  ctx: RunContext,
  { built, count }: RebuildProgress
) {
  const parts = await buildChunk(c, ctx);
  if (parts.length) count.total += parts.length - 1;
  else {
    count.done++;
    built.push(c.id);
  }
  ctx.emit({
    type: 'progress',
    phase: 'graph',
    done: count.done,
    total: count.total,
  });
  return parts;
}

/** A refresh's project, output, options and stream. */
export interface RefreshOptions {
  /** Already validated by refreshGraph under the same output lock. */
  events?: LoggedRunEvent[];
  root: string;
  out: string;
  opts?: Partial<RunOptions>;
  emit: Emit;
  signal?: AbortSignal;
  publish?: Publish;
  /** The shared graph cache (graph-cache.ts): on unless `enabled` is false. */
  cache?: CacheSettings;
}

// Stages chunk directory updates under a sibling temp folder and atomically swaps them into `<out>/chunks`
// only after replacement graph publication succeeds, avoiding partial in-place overwrites on abort or error.
function stageChunksDir(out: string) {
  const stageDir = join(out, `.chunks-stage-${process.pid}-${randomUUID()}`);
  mkdirSync(stageDir, { recursive: true });
  const chunksDir = join(out, 'chunks');

  // Keep old chunk directories until the entire publication succeeds.
  const backups: { dst: string; old?: string }[] = [];
  let committed = false;
  const swapDir = (src: string | null, dst: string) => {
    const old = existsSync(dst)
      ? `${dst}.old.${process.pid}.${randomUUID()}`
      : undefined;
    if (old) renameSync(dst, old);
    backups.push({ dst, old });
    if (src) renameSync(src, dst);
  };

  return {
    dir: stageDir,
    /** Atomically replaces the entire `chunks/` tree (used by full-plan `rerun`). */
    commitAll() {
      swapDir(stageDir, chunksDir);
    },
    /** Atomically swaps only rebuilt chunk subdirectories and removes superseded target IDs (used by `restitch`). */
    commitPartial(keepIds: ReadonlySet<string>, retiredIds: readonly string[]) {
      mkdirSync(chunksDir, { recursive: true });
      for (const entry of readdirSync(stageDir, { withFileTypes: true })) {
        if (!entry.isDirectory()) continue;
        swapDir(join(stageDir, entry.name), join(chunksDir, entry.name));
      }
      for (const oldId of retiredIds) {
        if (!keepIds.has(oldId)) {
          swapDir(null, join(chunksDir, oldId));
        }
      }
    },
    commit() {
      committed = true;
    },
    cleanup() {
      for (const { dst, old } of backups.reverse()) {
        if (!committed) {
          rmSync(dst, { recursive: true, force: true });
          if (old) renameSync(old, dst);
        } else if (old) rmSync(old, { recursive: true, force: true });
      }
      rmSync(stageDir, { recursive: true, force: true });
    },
  };
}

// A changed plan: the viewer drops every chunk, the whole root runs again, and its listing is kept for the next refresh.
async function rerun(
  state: RefreshState,
  listed: string[],
  {
    root,
    out,
    opts,
    emit,
    signal,
    publish,
    cache,
  }: RefreshOptions & { opts: RunOptions }
) {
  emit({
    type: 'note',
    level: 'warn',
    text: 'refresh: the snapshot plan or binding scope changed; rebuilding the requested root',
  });
  for (const c of state.chunks)
    emit({ type: 'chunk-reset', id: c.id, files: resetFiles(c, state, []) });
  const staged = stagePrevious(out, true);
  const stagedChunks = stageChunksDir(out);
  let D: GraphData;
  try {
    // A `skeleton` event carries one listing page's files.
    D = await runPipeline({
      root,
      out,
      chunksRoot: stagedChunks.dir,
      opts,
      signal,
      publish,
      cache,
      listed,
      emit,
    });
    signal?.throwIfAborted();
    stagedChunks.commitAll();
    staged.commit();
    stagedChunks.commit();
  } finally {
    stagedChunks.cleanup();
    staged.cleanup();
  }
  return D;
}

// No chunk holds a change: data.json keeps its graph; only files outside every chunk may have come or gone, and docs
// (never in a chunk) may have changed, so their links are read again. A graph left as it was is still marked checked
// now (its modification time), so files touched without a change no longer read as edited since it was written.
async function unchanged(
  state: RefreshState,
  found: Changes,
  out: string,
  root: string
) {
  const docs = await readLinks(
    state.D,
    root,
    found.files,
    state.D.links ?? [],
    out
  );
  const linksChanged =
    JSON.stringify([docs.links, docs.unresolved]) !==
    JSON.stringify([state.D.links ?? [], state.D.unresolvedLinks ?? []]);
  if (!found.added.length && !found.removed.length && !linksChanged) {
    // The first refresh makes a one-directory diff possible. Later no-ops
    // must preserve the last graph that was actually replaced.
    if (!existsSync(join(out, 'previous.json'))) keepPrevious(out);
    const now = new Date();
    utimesSync(join(out, 'data.json'), now, now);
    return state.D;
  }
  const staged = stagePrevious(out, true);
  try {
    state.D.links = docs.links;
    state.D.unresolvedLinks = docs.unresolved;
    state.D.uncoveredFiles = found.files.filter(p => !chunkOf(p, state.chunks));
    writeGraph(join(out, 'data.json'), state.D);
    writeFileAtomicSync(join(out, LISTING), JSON.stringify(found.files));
    staged.commit();
  } finally {
    staged.cleanup();
  }
  return state.D;
}

// The whole result after rebuilding `targets`: stitched again, checked, measured and written.
async function restitch(
  state: RefreshState,
  found: Targeted,
  ctx: RunContext,
  t0: number
) {
  const { root, out, opts, emit } = ctx;
  const phase: Phase = (id, s, extra = {}) =>
    emit({ type: 'phase', id, state: s, ms: Date.now() - t0, ...extra });
  for (const c of state.chunks) c.package = manifestName(root, c.path);
  const stagedChunks = stageChunksDir(out);
  const targetIds = found.targets.map(c => c.id);
  ctx.chunksRoot = stagedChunks.dir;
  try {
    phase('graph', 'start', {
      total: found.targets.length,
      note: `refresh: ${found.targets.length} of ${state.chunks.length} chunks`,
    });
    found.rebuilt = await rebuild(found.targets, ctx);
    phase('graph', 'done', { built: ctx.datas.size, total: ctx.chunks.length });
    if (!ctx.datas.size)
      throw new Error(
        `No chunk was built: ${ctx.chunks.map(c => `${c.id}: ${c.error}`).join('; ')}`
      );
    phase('stitch', 'start');
    const D = stitchPhase(ctx);
    phase('stitch', 'done', {
      crossImports: D.coverage.crossChunkImports,
      crossCalls: D.coverage.crossChunkCalls,
    });
    // Answers of the previous run carry over unless an edit could change them (lsp.ts carriedProbes).
    const edited = new Set([
      ...found.editedFiles,
      ...found.added,
      ...found.removed,
    ]);
    // A changed declaration can alter a caller in an untouched file. Every
    // answer in a rebuilt semantic snapshot must be probed again.
    const whole = new Set(found.rebuilt);
    const carried = carriedProbes(
      state.D,
      // A declaration in a sibling scope can change resolution in an unchanged file.
      file =>
        Boolean(opts.scopes) ||
        edited.has(file) ||
        whole.has(chunkOf(file, state.chunks)?.id ?? '')
    );
    const lsp: LspPlan =
      opts.lsp !== 'off'
        ? {
            run: true,
            start: `refresh: LSP for changed code; ${carried.sources.size} unchanged answers carried over`,
            carried,
          }
        : {
            run: false,
            note: `refresh: LSP not rerun (lsp ${opts.lsp}); calls are graph-only`,
          };
    const relist = Boolean(
      found.added.length ||
      found.removed.length ||
      !existsSync(join(out, LISTING))
    );
    const staged = stagePrevious(out, relist);
    try {
      await finishRun(D, ctx, phase, lsp);
      ctx.signal?.throwIfAborted();
      stagedChunks.commitPartial(new Set(ids(ctx.chunks)), targetIds);
      if (relist)
        writeFileAtomicSync(join(out, LISTING), JSON.stringify(found.files));
      staged.commit();
      stagedChunks.commit();
    } finally {
      staged.cleanup();
    }
    return D;
  } finally {
    stagedChunks.cleanup();
  }
}

// Stages the current data.json into a UUID temp sibling and atomically renames it onto previous.json only after
// the replacement graph succeeds, so no-op or failed refreshes never clobber previous.json.
function stagePrevious(out: string, relist = false) {
  const current = join(out, 'data.json');
  const previous = join(out, 'previous.json');
  const listing = join(out, LISTING);
  const savedListing =
    relist && existsSync(listing) ? readFileSync(listing) : undefined;
  const temp = atomicTempPath(previous);
  try {
    linkSync(current, temp);
  } catch (error) {
    if (!(error instanceof Error && 'code' in error && error.code === 'EXDEV'))
      throw error;
    copyFileSync(current, temp);
  }
  let committed = false;
  return {
    commit() {
      renameSync(temp, previous);
      committed = true;
    },
    cleanup() {
      if (!committed) {
        // finishRun may already have replaced data.json when a later callback fails.
        renameSync(temp, current);
        if (savedListing) writeFileAtomicSync(listing, savedListing);
        else if (relist) rmSync(listing, { force: true });
      }
      // Renaming two links to the same inode succeeds without moving either.
      rmSync(temp, { force: true });
    },
  };
}

function keepPrevious(out: string) {
  const staged = stagePrevious(out);
  try {
    staged.commit();
  } finally {
    staged.cleanup();
  }
}

// Refreshes <out> for the edits made in <root> since it was built; resolves to the new data.json.
// Events: chunk-reset (per rebuilt chunk) -> chunk/rows/progress -> stitched -> verify -> metrics -> refreshed.
export async function refreshRun(options: RefreshOptions) {
  // As for a build (pipeline.ts runPipeline): an unanswered setting keeps the default root.
  const engineRoot = await engineRootFor(
    options.root,
    recordedWorkspace(options.out)
  ).catch(() => null);
  return withEngineRoot(engineRoot, () =>
    reportTools(options.emit, () => refreshResult(options))
  );
}

// The engine workspace the build recorded in its run header (pipeline.ts RunHeaderEvent), when it did.
function recordedWorkspace(out: string) {
  const workspace = runHeader(out)?.workspace;
  return typeof workspace === 'string' ? workspace : null;
}

/** Reuse the refresh detector without publishing, refreshing or registering the input. */
export function captureCheck(out: string, D: GraphData, root: string) {
  const state = savedPlan(out, D, {});
  const datas = new Map<string, Pick<SectionData, 'snapshot' | 'frozen'>>();
  for (const chunk of D.chunks ?? []) {
    if (!chunk.built || !chunk.native?.graph || !chunk.native.path)
      throw new Error(
        'Capture needs a native snapshot for every selected chunk. Rebuild the graph.'
      );
    datas.set(chunk.id, {
      frozen: false,
      snapshot: {
        root: chunk.native.path,
        id: chunk.native.graph,
        isPartial: false,
      },
    });
  }
  if (!datas.size)
    throw new Error(
      'Capture needs a saved build with retained native snapshots.'
    );
  state.options.scopes = selectedScopes(root, state.options);
  return async (phase: string) => {
    const engineRoot = await engineRootFor(root, recordedWorkspace(out));
    await withEngineRoot(engineRoot, async () => {
      const { graphBatch, extensions } = await prepareGraphRun();
      let warning: string | undefined;
      const changes = await detect(
        { ...state, datas },
        {
          root,
          graphBatch,
          extensions,
          jobs: state.options.jobs,
          emit: event => {
            if (event.type === 'note' && typeof event.text === 'string')
              warning ??= event.text;
          },
        }
      );
      if (
        changes.changed.size ||
        changes.added.length ||
        changes.removed.length
      ) {
        const file =
          changes.editedFiles[0] ?? changes.added[0] ?? changes.removed[0];
        const why = file
          ? `sources changed (${file})`
          : 'freshness could not be verified';
        throw new Error(
          `Capture stopped ${phase} because ${why}. Refresh the saved graph and retry.${warning ? ` ${warning}` : ''}`
        );
      }
    });
  };
}

async function refreshResult({
  events,
  root,
  out,
  opts = {},
  emit,
  signal,
  publish,
  cache = { enabled: true },
}: RefreshOptions) {
  const t0 = Date.now();
  // The per-user registry finds this result for `query <root>` wherever it lives (registry.ts).
  const contract = await prepareGraphRun();
  const state = loadResult(out, opts, events);
  const options = state.options;
  options.scopes = selectedScopes(root, options);
  if (!options.scopes && options.maxDepth === undefined)
    recordRun(root, out, text => emit({ type: 'note', level: 'warn', text }));
  const detected = await detect(state, {
    root,
    emit,
    jobs: options.jobs,
    graphBatch: contract.graphBatch,
    extensions: contract.extensions,
    signal,
  });
  const summary = {
    changed: detected.editedFiles,
    added: detected.added,
    removed: detected.removed,
  };
  const hasTreeChange =
    detected.changed.size || detected.added.length || detected.removed.length;
  // An explicit selection or stable package partition keeps its semantic roots until manifests change.
  const scoped =
    options.scopes &&
    options.scopes.length === state.chunks.length &&
    state.chunks.every(
      (c, i) => !c.exclude?.length && c.path === options.scopes?.[i]
    );
  const candidatePlan =
    !detected.manifestsChanged && hasTreeChange
      ? planBuild(detected.files, {
          whole: options.whole,
          scopes: options.scopes,
          partitioned: options.partitioned,
          maxFiles: options.maxFiles,
          maxDepth: options.maxDepth,
          extensions: contract.extensions,
        })
      : undefined;
  const stablePartitioned =
    Boolean(candidatePlan?.partitionedByPlan) &&
    candidatePlan!.snapshots.length === state.chunks.length &&
    candidatePlan!.snapshots.every(
      (s, i) =>
        s.id === state.chunks[i].id &&
        s.path === state.chunks[i].path &&
        JSON.stringify(s.exclude ?? []) ===
          JSON.stringify(state.chunks[i].exclude ?? [])
    );
  const replan =
    detected.manifestsChanged ||
    (hasTreeChange &&
      !scoped &&
      !stablePartitioned &&
      state.D.coverage.bindingScope !== 'repository');
  const plan = !replan && detected.changed.size ? candidatePlan : undefined;
  if (replan || (plan && !plan.snapshots.length)) {
    const D = await rerun(state, detected.files, {
      root,
      out,
      opts: options,
      emit,
      signal,
      publish,
      cache,
    });
    emit({
      type: 'refreshed',
      ms: Date.now() - t0,
      chunks: ids(D.chunks ?? []),
      plan: true,
      ...summary,
    });
    return D;
  }
  const found: Targeted = Object.assign(detected, {
    targets: state.chunks.filter(c => detected.changed.has(c.id)),
  });
  if (!plan) {
    const D = await unchanged(state, found, out, root);
    emit({ type: 'refreshed', ms: Date.now() - t0, chunks: [], ...summary });
    return D;
  }
  if (found.added.length)
    emit({
      type: 'skeleton',
      files: found.added,
      page: 1,
      total: found.files.length,
    });
  for (const c of found.targets)
    emit({
      type: 'chunk-reset',
      id: c.id,
      files: resetFiles(c, state, found.removed),
    });
  // `changed` reaches the wiki (pipeline.ts finishRun): pages holding these files get their notes marked stale.
  const changed = [
    ...new Set([...found.editedFiles, ...found.added, ...found.removed]),
  ];
  // Keep each native scope's identity and update only its own source count.
  const { snapshots, partitions, selected } = plan;
  const counts = new Map(snapshots.map(c => [c.path, c.files]));
  for (const c of found.targets) c.files = counts.get(c.path)!;
  const ctx: RunContext = {
    root,
    out,
    opts: options,
    emit,
    signal,
    publish,
    contract,
    files: found.files,
    partitions,
    selected,
    partitionedByPlan: plan.partitionedByPlan,
    chunks: state.chunks,
    datas: state.datas,
    used: new Set(ids(state.chunks)),
    changed,
    previousLinks: state.D.links ?? [],
    cache: new RunCache(cache, emit),
  };
  const D = await restitch(state, found, ctx, t0);
  emit({
    type: 'refreshed',
    ms: Date.now() - t0,
    chunks: found.rebuilt,
    ...summary,
  });
  return D;
}
