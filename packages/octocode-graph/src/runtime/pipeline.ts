// The whole run as one event stream: list files (structureSearch pages), plan chunks, ingest them in parallel
// (graph pages stream as rows), stitch, cross-check calls with LSP, check files, compute graph metrics, write data.json.
// The live server and the headless build consume the same events; data.json is their fold.
import { trace, tracing } from './lib/trace.ts';
import { checkRunHeaders } from './lib/run-output.ts';
import { writeGraph } from './lib/write-graph.ts';
import { gunzipSync } from 'node:zlib';
import { execFile } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  rmSync,
} from 'node:fs';
import { availableParallelism } from 'node:os';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { promisify } from 'node:util';
import { safeContainedFile } from './contain.ts';
import { writeFileAtomicSync } from './out-lock.ts';
import {
  errorMessage,
  octocode,
  withToolHook,
  prepareGraphRun,
  answerBase,
  nativeWorkspaceRoot,
  engineRootFor,
  withEngineRoot,
} from './lib.ts';
import type { GraphLimits } from './lib.ts';
import { graphSource, refine, name } from './plan.ts';
import { planBuild, selectedScopes, SourceLimit } from './build-plan.ts';
import {
  chunkMaxDepth,
  depthExcludeGlob,
  effectiveExcludes,
  matchesExclude,
  pathDepth,
  sectionExcludes,
} from './exclude.ts';
import { findPackageManifest, readPackageName } from './manifests.ts';
import { buildSection, CHUNK_DATA } from './section.ts';
import type { SectionEmit, StreamedRows } from './section.ts';
import { chunkDeclarations, chunkOf, stitch } from './stitch.ts';
import { RunCache, type CacheSettings } from './graph-cache.ts';
import { computeMetrics } from './metrics.ts';
import { describeCall, pagedTool, responseShape, rowsOf } from './tools.ts';
import { writeBrief } from './render.ts';
import {
  lspPhase,
  lspMatch,
  lspReasons,
  receiverCallSources,
  type CarriedProbes,
  warmLanguageServers,
} from './lsp.ts';
import { readLinks } from './links.ts';
import { recordRun } from './registry.ts';
import {
  workspaceExternals,
  workspaceNote,
  type OutsideImportRow,
} from './workspace-scope.ts';
import type { LspData, LspEvent } from './lsp.ts';
import { verifyPhase } from './verify.ts';
import { measurePackages } from './package-closure.ts';
import { buildWiki } from './wiki.ts';
import type {
  Chunk,
  Emit,
  FileMetrics,
  GraphData,
  Link,
  MeasuredGraph,
  RunEvent,
  RunOptions,
  SectionData,
  UnansweredProbe,
} from './types.ts';
import { prefixOf } from '../ids.ts';

// `jobs`: concurrent tool calls per chunk. The warm server runs graph pages in parallel: on 12 cores one page took
// 0.065 s alone and 0.015 s of wall time each at 12 concurrent calls, so throughput follows the cores.
export const defaults = (): RunOptions => ({
  jobs: availableParallelism(),
  ingestJobs: Math.max(1, Math.floor(availableParallelism() / 4)),
  lsp: 'smart',
  whole: false,
  exclude: [],
});

/** A live viewer's reader of the graph while a run finishes; null once data.json is final. */
export type Publish = (read: (() => MeasuredGraph) | null) => void;

/** A run in progress: its options and stream, the plan, the engine's limits and the chunk data built so far. */
export interface RunContext {
  root: string;
  out: string;
  /** Optional staging directory for chunk outputs during incremental refresh (defaults to `join(out, 'chunks')`). */
  chunksRoot?: string;
  opts: RunOptions;
  emit: Emit;
  signal?: AbortSignal;
  publish?: Publish;
  files: string[];
  chunks: Chunk[];
  partitions?: Chunk[];
  selected?: Map<string, string[]>;
  /** Lazily built chunk-id -> root-relative files index (invalidated when chunks split). */
  chunkFileIndex?: {
    chunksLen: number;
    byId: Map<string, string[]>;
    uncovered: string[];
  };
  /** true when package partitions were scheduled as parallel snapshots by planBuild. */
  partitionedByPlan?: boolean;
  contract: GraphLimits;
  datas: Map<string, SectionData>;
  used: Set<string>;
  /** Files a refresh found changed, added or removed: their wiki pages' notes go stale. */
  changed?: string[];
  /** The links of the graph a refresh replaces: a citation whose cited span changed since then is stale. */
  previousLinks?: Link[];
  /** The shared graph cache (graph-cache.ts): chunk results and LSP answers other runs computed. */
  cache?: RunCache;
}

/** Reports one phase's state (start, done, skipped) with its elapsed time. */
export type Phase = (
  id: string,
  state: string,
  extra?: Record<string, unknown>
) => void;

/** Whether the LSP pass runs, and the note it starts with or is skipped for. */
export interface LspPlan {
  run: boolean;
  note?: string;
  start?: string;
  /** A refresh's previous answers that still hold (lsp.ts carriedProbes). */
  carried?: CarriedProbes;
}

/** The `run` header event: the project, the output directory and the options of a run. */
export interface RunHeaderEvent extends RunEvent {
  type: 'run';
  root: string;
  name: string;
  out: string;
  options: RunOptions;
  startedAt: string;
  /** The engine's workspace root for this run: a refresh started elsewhere roots the engine there (lib.ts). */
  workspace?: string;
}

/** The `plan` event: the chunk plan before any chunk is built. */
export interface PlanEvent extends RunEvent {
  type: 'plan';
  chunks: Pick<Chunk, 'id' | 'path' | 'files' | 'loose' | 'package'>[];
  whole: boolean;
}

/** A `skeleton` event: one page of the file listing. */
export interface SkeletonEvent extends RunEvent {
  type: 'skeleton';
  files: string[];
  page: number;
  total?: number;
}

/** A `phase` or `chunk` event: what a progress line names. */
export interface ProgressEvent extends RunEvent {
  type: 'phase' | 'chunk';
  id: string;
  state: string;
  build?: string;
  error?: string;
}

/** An event read back from events.jsonl: every logged event carries its sequence number. */
export type LoggedRunEvent = RunEvent & { seq: number };

/**
 * One structureSearch `paths` entry: a row path (from the workspace, or from the answer's `root`), or a folder group
 * `{"<folder>/": [names]}` whose key is the folder's row path and `/`.
 */
type ListedEntry = string | Record<string, string[]>;

/** The row paths a `paths` listing names: each entry's own path, each group's folder joined with each name. */
export const listedPaths = (entries: readonly ListedEntry[]) =>
  entries.flatMap(entry =>
    typeof entry === 'string'
      ? [entry]
      : Object.entries(entry).flatMap(([folder, names]) =>
          names.map(file => `${folder}${file}`)
        )
  );

// Tool calls become `tool` events: what ran, which page or cursor, rows, time, bytes, errors.
// Tool ids are unique across every run and refresh that share one events.jsonl: a per-hook run prefix, because the
// call counter restarts in each process.
export function reportTools<T>(emit: Emit, task: () => T) {
  const run = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  return withToolHook(({ id: n, state, args, ms, bytes, error, value }) => {
    const call = describeCall(args);
    const id = `${run}-${n}`;
    if (state === 'start') emit({ type: 'tool', id, state, ...call });
    else
      emit({
        type: 'tool',
        id,
        state: error ? 'error' : 'done',
        ...call,
        ms,
        bytes,
        ...responseShape(value),
        ...(error ? { error } : {}),
      });
  }, task);
}

const execFileAsync = promisify(execFile);
const GIT_LS_TIMEOUT_MS = 10_000;
const GIT_LS_MAX_BUFFER = 64 * 1024 * 1024;

// File skeleton from structureSearch, page by page; paths come back workspace-relative.
export async function listFiles(
  root: string,
  emit: Emit,
  file?: string,
  signal?: AbortSignal,
  exclude: string[] = [],
  maxDepth?: number
) {
  signal?.throwIfAborted();
  if (file) {
    const files = statSync(join(root, file), {
      throwIfNoEntry: false,
    })?.isFile()
      ? [file]
      : [];
    emit({ type: 'skeleton', files, page: 1, total: files.length });
    return files;
  }
  const files: string[] = [];
  try {
    const base = await nativeWorkspaceRoot();
    let page = 0;
    await pagedTool(
      'structureSearch',
      {
        queries: [
          {
            operation: 'files',
            path: root,
            entryType: 'file',
            view: 'paths',
            ...(exclude.length && { exclude }),
            ...(maxDepth !== undefined && { maxDepth }),
          },
        ],
      },
      {
        retainPages: false,
        ...(signal && {
          run: (tool, input) =>
            octocode([tool, '--json', JSON.stringify(input)], {
              partial: true,
              signal,
            }),
        }),
        onResult: result => {
          signal?.throwIfAborted();
          const from = answerBase(result.data, base);
          const rows = listedPaths(
            rowsOf<ListedEntry>([{ results: [result] }], 'files')
          ).map(path => relative(root, resolve(from, path)));
          for (const path of rows) files.push(path);
          emit({
            type: 'skeleton',
            files: rows,
            page: ++page,
            total: result.data?.pagination?.total,
          });
        },
      }
    );
  } catch (error) {
    signal?.throwIfAborted();
    if (error instanceof SourceLimit) throw error;
    if (
      error instanceof Error &&
      'errorClass' in error &&
      error.errorClass === 'refused'
    )
      throw error;
    // git lists the same tracked and unignored files when structureSearch is unavailable.
    emit({
      type: 'note',
      level: 'warn',
      text: `structureSearch listing failed, using git ls-files: ${errorMessage(error)}`,
    });
    let raw: string;
    try {
      const res = await execFileAsync(
        'git',
        ['-C', root, 'ls-files', '--cached', '--others', '--exclude-standard'],
        {
          encoding: 'utf8',
          timeout: GIT_LS_TIMEOUT_MS,
          maxBuffer: GIT_LS_MAX_BUFFER,
          ...(signal && { signal }),
          env: { ...process.env, GIT_OPTIONAL_LOCKS: '0' },
        }
      );
      raw = res.stdout;
    } catch (gitError) {
      signal?.throwIfAborted();
      throw new Error(
        `structureSearch failed (${errorMessage(error)}) and git ls-files fallback failed (${errorMessage(gitError)})`,
        { cause: gitError }
      );
    }
    const rows = raw
      .split('\n')
      .filter(
        p =>
          p &&
          (maxDepth === undefined || pathDepth(p) <= maxDepth) &&
          existsSync(join(root, p))
      );
    for (const path of rows) files.push(path);
    emit({ type: 'skeleton', files: rows, page: 1, total: rows.length });
  }
  return [...new Set(files)].filter(
    p =>
      !p.startsWith('..') &&
      (maxDepth === undefined || pathDepth(p) <= maxDepth)
  );
}

// Keep all saved ids relative to the repository while native only lists selected roots.
export async function listSelection(
  root: string,
  emit: Emit,
  opts: RunOptions,
  extensions: ReadonlySet<string>,
  signal?: AbortSignal
) {
  const { maxFiles, maxDepth } = opts;
  const exclude = effectiveExcludes(opts);
  const seen = new Set<string>();
  const publish: Emit = event => {
    if (maxFiles && event.type === 'skeleton') {
      for (const path of (event as SkeletonEvent).files) {
        if (
          !graphSource(path, extensions) ||
          matchesExclude(path, exclude) ||
          (maxDepth !== undefined && pathDepth(path) > maxDepth)
        )
          continue;
        seen.add(path);
        if (seen.size > maxFiles) throw new SourceLimit(maxFiles);
      }
    }
    emit(event);
  };
  if (!opts.scopes)
    return listFiles(root, publish, opts.file, signal, exclude, maxDepth);
  const files: string[] = [];
  let page = 0;
  for (const scope of opts.scopes) {
    const prefix = (path: string) => `${scope}/${path}`;
    const scopeDepth =
      maxDepth !== undefined ? maxDepth - pathDepth(scope) : undefined;
    if (scopeDepth !== undefined && scopeDepth < 1) continue;
    const rows = await listFiles(
      join(root, scope),
      event => {
        if (event.type !== 'skeleton') return emit(event);
        publish({
          type: 'skeleton',
          files: (event as SkeletonEvent).files.map(prefix),
          page: ++page,
        });
      },
      undefined,
      signal,
      sectionExcludes(scope, exclude),
      scopeDepth
    );
    for (const path of rows) files.push(prefix(path));
  }
  return files;
}

export function manifestName(root: string, dir: string): string | undefined {
  return readPackageName(root, dir);
}

// Graph rows with ids relative to the repository root, so every chunk's pages share one id space.
// A section streams the rows of the operation `kind` names (section.ts StreamedRows).
function rebase(kind: string, rows: unknown[], prefix: string) {
  const p = <T>(id: T) =>
    typeof id === 'string' && !id.startsWith('pkg:') ? prefix + id : id;
  if (kind === 'files')
    return (rows as StreamedRows['files']).map(n => ({
      id: p(n.id),
      language: n.language,
      roles: n.roles ?? [],
    }));
  if (kind === 'symbols')
    return (rows as StreamedRows['symbols']).map(x => ({
      id: p(x.id),
      file: p(x.path),
      name: x.symbolName,
      kind: x.kind,
      line: x.line,
      endLine: x.endLine,
      exported: !!x.exported,
    }));
  return (rows as StreamedRows['witnesses']).map(w => ({
    edge: w.edge,
    from: p(w.from),
    to: p(w.to),
    file: p(w.path),
    line: w.line,
    confidence: w.confidence,
    via: w.via,
    test: !!w.test,
  }));
}

function ensureChunkFileIndex(ctx: RunContext) {
  if (ctx.chunkFileIndex?.chunksLen === ctx.chunks.length)
    return ctx.chunkFileIndex;
  const byId = new Map<string, string[]>(ctx.chunks.map(c => [c.id, []]));
  const uncovered: string[] = [];
  for (const p of ctx.files) {
    const owner = chunkOf(p, ctx.chunks);
    if (owner) byId.get(owner.id)?.push(p);
    else uncovered.push(p);
  }
  ctx.chunkFileIndex = { chunksLen: ctx.chunks.length, byId, uncovered };
  return ctx.chunkFileIndex;
}

// The listed files a chunk owns, relative to its section (a file section: the file's name).
function chunkFiles(c: Chunk, ctx: RunContext) {
  if (ctx.opts.file) return [ctx.opts.file.split('/').pop()!];
  const selected = ctx.selected?.get(c.path);
  if (selected && !c.exclude?.length) return selected;
  const prefix = prefixOf(c.path);
  return (ensureChunkFileIndex(ctx).byId.get(c.id) ?? []).map(p =>
    p.slice(prefix.length)
  );
}

// Stream a cache hit once per kind, just as event replay reads it.
function replayChunk(c: Chunk, ctx: RunContext, d: SectionData) {
  for (const kind of ['files', 'witnesses', 'symbols']) {
    const rows = chunkRows(kind, d, prefixOf(c.path));
    ctx.emit({
      type: 'rows',
      chunk: c.id,
      kind,
      rows,
      page: 1,
      total: rows.length,
    });
  }
}

// One chunk's snapshot and graph pages; `ctx.datas` receives its data. A chunk the graph refuses as too broad
// is refined into parts that replace it in `ctx.chunks` and are returned for building. An unchanged chunk another
// run built comes from the graph cache without paging.
export async function buildChunk(c: Chunk, ctx: RunContext): Promise<Chunk[]> {
  ctx.signal?.throwIfAborted();
  const { root, out, opts, emit } = ctx;
  const t0 = Date.now();
  emit({ type: 'chunk', id: c.id, state: 'ingesting' });
  const onRows: SectionEmit = (kind, rows, page) => {
    if (kind === 'snapshot')
      emit({ type: 'chunk', id: c.id, state: 'paging', snapshot: page });
    else if (kind === 'build')
      emit({ type: 'chunk', id: c.id, state: 'ingesting', build: page.line });
    else
      emit({
        type: 'rows',
        chunk: c.id,
        kind,
        rows: rebase(kind, rows, prefixOf(c.path)),
        page: page.page,
        total: page.total,
      });
  };
  try {
    // A selected or depth-limited fragment keeps its native gaps even before deeper subtrees or scopes join it.
    const cross =
      Boolean(opts.scopes) ||
      opts.maxDepth !== undefined ||
      ctx.chunks.length > 1;
    const section = join(root, opts.file ?? c.path);
    const remDepth = opts.file
      ? undefined
      : chunkMaxDepth(c.path, opts.maxDepth);
    const rootExcludes = effectiveExcludes(opts);
    const exclude = [
      ...new Set([
        ...(opts.file ? rootExcludes : sectionExcludes(c.path, rootExcludes)),
        ...(c.exclude ?? []),
        ...(remDepth !== undefined
          ? [remDepth >= 1 ? depthExcludeGlob(remDepth) : '**']
          : []),
      ]),
    ];
    const probe = await ctx.cache?.chunk({
      id: c.id,
      section,
      sectionDir: opts.file ? dirname(section) : section,
      files: chunkFiles(c, ctx),
      exclude,
      file: opts.file ?? null,
      cross,
      extensions: ctx.contract.extensions,
    });
    const dir = join(ctx.chunksRoot ?? join(out, 'chunks'), c.id);
    let cached = false;
    const d = await buildSection(section, {
      out: dir,
      ...ctx.contract,
      jobs: opts.jobs,
      exclude,
      emit: onRows,
      signal: ctx.signal,
      cross,
      restore: async snap => {
        if (!probe?.hit) return null;
        const restored = await probe.restore(dir, snap);
        cached = restored !== null;
        return restored;
      },
      partitions: () => {
        if (c.path !== '.' || c.exclude?.length || !ctx.partitions) return [];
        const groups = new Map(
          ctx.partitions.map(part => [part.id, [] as string[]])
        );
        for (const file of ctx.files) {
          const owner = chunkOf(file, ctx.partitions);
          if (owner) groups.get(owner.id)?.push(file);
        }
        return [...groups.values()];
      },
    });
    if (cached) replayChunk(c, ctx, d);
    else await probe?.store(dir, d);
    ctx.datas.set(c.id, d);
    emit({
      type: 'chunk',
      id: c.id,
      state: 'done',
      ms: Date.now() - t0,
      counts: d.coverage,
      ...(probe && { cache: cached ? 'hit' : probe.key ? 'miss' : 'off' }),
    });
    return [];
  } catch (error) {
    const message = errorMessage(error);
    const refined = /scopeTooBroad/.test(message)
      ? refine(c, ctx.files, ctx.contract.extensions)
      : null;
    if (!refined) {
      c.error = message.split('\n')[0];
      emit({
        type: 'chunk',
        id: c.id,
        state: 'error',
        ms: Date.now() - t0,
        error: c.error,
      });
      return [];
    }
    const parts = name(refined, ctx.used);
    for (const p of parts) p.package = manifestName(root, p.path);
    ctx.chunks.splice(ctx.chunks.indexOf(c), 1, ...parts);
    ctx.chunkFileIndex = undefined;
    emit({
      type: 'chunk',
      id: c.id,
      state: 'split',
      ms: Date.now() - t0,
      into: parts.map(({ id, path, files, loose }) => ({
        id,
        path,
        files,
        loose,
      })),
    });
    return parts;
  }
}

// A dynamic queue, largest first. Chunk builds overlap (the engine's workspace lock covers only publication,
// ast_graph/store/build_lock.rs), so the run takes as long as its longest slot: one slot always holds the largest
// remaining chunk, which bounds the total, and the other slots take the smallest so the viewer fills in early.
// Refined parts join the queue while the other chunks keep building.
const bySize = (a: Chunk, b: Chunk) => b.files - a.files;
async function buildAll(ctx: RunContext) {
  const queue = [...ctx.chunks].toSorted(bySize);
  const running = new Set<Chunk>();
  let done = 0;
  let failed = false;
  await new Promise<void>((finish, fail) => {
    const next = () => {
      if (failed) return;
      if (ctx.signal?.aborted) queue.length = 0;
      if (!queue.length && !running.size) return finish();
      while (running.size < ctx.opts.ingestJobs && queue.length) {
        const holdsLargest = [...running].some(r => r.files >= queue[0].files);
        // The loop runs only while the queue holds a chunk.
        const c = (holdsLargest ? queue.pop() : queue.shift())!;
        running.add(c);
        void buildChunk(c, ctx).then(
          parts => {
            queue.push(...parts);
            queue.sort(bySize);
            running.delete(c);
            done += parts.length ? 0 : 1;
            ctx.emit({
              type: 'progress',
              phase: 'graph',
              done,
              total: ctx.chunks.length,
            });
            next();
          },
          (error: unknown) => {
            failed = true;
            queue.length = 0;
            running.delete(c);
            fail(error);
          }
        );
      }
    };
    next();
  });
}

// Every node and edge carries where it lives: repository-relative path, absolute path and lines.
function packageManifests(
  D: GraphData,
  chunks: readonly Chunk[],
  root: string
) {
  for (const f of D.files.filter(x => x.kind === 'package')) {
    const owner = chunks.find(c => c.id === f.chunk);
    const dir = owner?.path ?? '.';
    f.manifest = findPackageManifest(root, dir);
  }
}

// A root inside a workspace imports the workspace's other packages from outside (package nodes, or imports left
// unresolved out of the root): the build says which, how many imports each had, and the build of the workspace root
// that stitches them (workspace-scope.ts).
function scopeNotes(
  D: GraphData,
  unresolved: OutsideImportRow[],
  { root, opts, emit }: RunContext
) {
  const scoped = workspaceExternals(
    root,
    { externals: D.externals ?? [], unresolved },
    {
      ...(opts.lsp !== defaults().lsp && { lsp: opts.lsp }),
      exclude: opts.exclude,
      ...(opts.prod && { prod: true }),
    }
  );
  if (!scoped.length) return;
  D.coverage.workspaceExternals = scoped;
  for (const w of scoped)
    emit({ type: 'note', level: 'warn', text: workspaceNote(w) });
}

export function stitchPhase(ctx: RunContext) {
  const { root, chunks, datas, files, emit } = ctx;
  const s = stitch({ root, chunks, datas, files });
  const D = s.whole;
  const shared =
    chunks.length === 1 && chunks[0].path === '.' && !chunks[0].exclude?.length;
  D.coverage.bindingScope = shared ? 'repository' : 'partitioned';
  D.exportPartitions = ctx.partitions?.map(
    ({ id, path, files: count, exclude }) => ({
      id,
      path,
      files: count,
      ...(exclude?.length && { exclude }),
    })
  );
  if (shared) {
    D.coverage.note =
      'One native snapshot resolves the requested repository scope. Export partitions share its binding context. Native unresolved calls and confidence remain authoritative; syntax candidates still need language-server confirmation.';
  } else {
    D.coverage.isPartial = true;
    D.coverage.partialReasons = [
      ...new Set([
        ...(D.coverage.partialReasons ?? []),
        'bindingScopePartitioned',
      ]),
    ];
    if (ctx.opts?.scopes) {
      D.coverage.scopes = ctx.opts.scopes;
      D.coverage.partialReasons.push('selectedScopes');
      D.coverage.note =
        'Only selected directories were analyzed. Other directories were not inventoried. Cross-scope calls, cycles and findings may be incomplete.';
    } else if (ctx.partitionedByPlan || ctx.opts?.partitioned) {
      D.coverage.note =
        'Package partitions were ingested as parallel snapshots and stitched across package boundaries. Cross-partition bindings, cycles and findings can be incomplete; pass --whole for one repository snapshot.';
    } else
      D.coverage.note =
        'The native scope limit required separate snapshots. All retained evidence is available, but cross-partition bindings, cycles and findings can be incomplete. Narrow the requested scope or adjust the native owning limit to obtain one semantic snapshot.';
  }
  if (ctx.opts?.prod) {
    D.coverage.prod = true;
    D.coverage.isPartial = true;
    D.coverage.partialReasons = [
      ...new Set([...(D.coverage.partialReasons ?? []), 'testsExcluded']),
    ];
    D.coverage.note = `${D.coverage.note ? `${D.coverage.note} ` : ''}Test, benchmark and fixture files were excluded (--prod).`;
  }
  if (ctx.opts?.maxDepth !== undefined) {
    D.coverage.maxDepth = ctx.opts.maxDepth;
    D.coverage.isPartial = true;
    D.coverage.partialReasons = [
      ...new Set([...(D.coverage.partialReasons ?? []), 'maxDepthLimited']),
    ];
    D.coverage.note = `${D.coverage.note ? `${D.coverage.note} ` : ''}Only files up to directory depth ${ctx.opts.maxDepth} were included (--max-depth ${ctx.opts.maxDepth}).`;
  }
  D.snapshot.isPartial = D.coverage.isPartial;
  D.snapshot.partialReasons = D.coverage.partialReasons;
  if (ctx.opts?.file) D.section = join(root, ctx.opts.file);
  scopeNotes(D, s.unresolved, ctx);
  // One chunk: keep its section-wide health, which stitching cannot merge across chunks.
  if (datas.size === 1)
    D.insights.health = [...datas.values()][0].insights.health;
  D.uncoveredFiles = [...ensureChunkFileIndex(ctx).uncovered];
  const nativePin = (id: string) => {
    const data = datas.get(id);
    return data?.snapshot && !data.frozen
      ? { path: data.snapshot.root, graph: data.snapshot.id }
      : undefined;
  };
  D.chunks = chunks.map(
    ({ id, path, files: n, loose, exclude, package: pkg, error }) => ({
      id,
      path,
      files: n,
      loose,
      exclude,
      package: pkg,
      built: datas.has(id),
      native: nativePin(id),
      error,
    })
  );
  packageManifests(D, chunks, root);
  emit({
    type: 'stitched',
    imports: D.imports.filter(e => e.crossChunk),
    calls: D.calls.filter(e => e.crossChunk),
    packages: D.files
      .filter(f => f.kind === 'package')
      .map(({ id, label, chunk, manifest }) => ({
        id,
        label,
        chunk,
        manifest,
      })),
    unresolved: s.unresolved,
    uncovered: D.uncoveredFiles,
  });
  return D;
}

// The checkpoint answers immediately. Live queries derive a new index only after the graph changes.
export async function finishRun(
  D: GraphData,
  ctx: RunContext,
  phase: Phase,
  lsp: LspPlan
) {
  const { root, out, opts, emit, signal, publish } = ctx;
  let status = 'pending';
  if (signal?.aborted) status = 'cancelled';
  else if (!lsp.run) status = 'off';
  else if (ctx.contract.lspBatch === null) status = 'lspSearch unavailable';
  D.callStats = {
    mode: 'graph',
    lsp: status,
    probed: 0,
    resolved: 0,
    both: 0,
    graphOnly: 0,
    lspOnly: 0,
  };
  const needsCheckpoint = status === 'pending' || Boolean(publish);
  let current: GraphData | null | undefined;
  function readLive() {
    if (!current) {
      current = { ...D };
      computeMetrics(current);
    }
    // computeMetrics measured the copy.
    return current as MeasuredGraph;
  }
  const checkpoint = join(out, 'stitched.json');
  if (needsCheckpoint) {
    writeGraph(checkpoint, readLive());
    publish?.(readLive);
  }
  try {
    if (needsCheckpoint) {
      emit({
        ...metricsEvent(readLive()),
        type: 'graph-ready',
        data: checkpoint,
      });
    }
    if (status !== 'pending') {
      phase('lsp', 'skipped', { note: status === 'off' ? lsp.note : status });
    } else {
      phase('lsp', 'start', lsp.start ? { note: lsp.start } : {});
      const unanswered: UnansweredProbe[] = [];
      const allDeclarations = [...chunkDeclarations(ctx.chunks, ctx.datas)];
      // A pending pass has lspSearch's batch limit (an unavailable tool is not pending).
      D.callStats = await lspPhase(D, {
        root,
        signal,
        mode: opts.lsp,
        declarations: allDeclarations,
        receiverSources: receiverSourcesOf(ctx),
        carried: lsp.carried,
        cache: await ctx.cache?.probes(root, {
          declarations: allDeclarations,
          options: {
            exclude: effectiveExcludes(opts),
            scopes: opts.scopes,
            maxDepth: opts.maxDepth,
            file: opts.file ?? null,
          },
          imports: D.imports,
        }),
        jobs: opts.jobs,
        batchSize: ctx.contract.lspBatch!,
        emit(event) {
          if (event.type === 'lsp') {
            // lspPhase's `lsp` events.
            const batch = event as LspEvent;
            unanswered.push(...batch.unansweredAdded);
            D.callStats = { ...batch.stats, unanswered };
            D.coverage.calls = D.calls.length;
            current = null;
          }
          emit(event);
        },
      });
      current = null;
      phase(
        'lsp',
        D.callStats.probed || cachedAnswers(D) ? 'done' : 'skipped',
        {
          note: D.callStats.lsp,
          lspState: D.callStats.lsp,
        }
      );
    }
    return await finishVerified(D, ctx, phase);
  } finally {
    publish?.(null);
  }
}

// Declarations the LSP pass answered from the graph cache (lsp.ts `cached`).
const cachedAnswers = (D: GraphData) =>
  (D.callStats as { cached?: number } | undefined)?.cached ?? 0;

const CALLABLE_OR_MEMBER = new Set([
  'function',
  'method',
  'constructor',
  'macro',
  'module',
  'label',
  'property',
  'impl',
]);

// The functions holding a receiver call no rule bound to a method some chunk declares (lsp.ts receiverCallSources),
// as root-relative ids.
function receiverSourcesOf(ctx: RunContext) {
  if (!ctx.chunks.some(c => ctx.datas.get(c.id)?.unresolvedCalls?.length))
    return [];
  const all = [...chunkDeclarations(ctx.chunks, ctx.datas)];
  const declared = new Set(
    all
      .filter(d => d.kind === 'method' || d.kind === 'function')
      .map(d => d.name)
  );
  // Type names some chunk declares: a receiver typed by anything else is a std or external type.
  const types = new Set(
    all.filter(d => !CALLABLE_OR_MEMBER.has(d.kind)).map(d => d.name)
  );
  const rows = ctx.chunks.flatMap(c => {
    return (ctx.datas.get(c.id)?.unresolvedCalls ?? []).map(u => ({
      from: prefixOf(c.path) + u.from,
      targetName: u.targetName,
      receiverType: u.receiverType,
    }));
  });
  return receiverCallSources(rows, declared, types);
}

async function finishVerified(D: GraphData, ctx: RunContext, phase: Phase) {
  const { root, out, opts, emit, signal } = ctx;
  signal?.throwIfAborted();
  phase('verify', 'start', { total: D.files.length });
  const verifyStart = performance.now();
  const checked = await verifyPhase(D, {
    root,
    chunks: ctx.chunks,
    datas: ctx.datas,
    emit,
    signal,
    jobs: opts.jobs,
    graphBatch: ctx.contract.graphBatch,
  });
  trace('verify', verifyStart);
  phase('verify', 'done', {
    note: `${checked.ok}/${checked.checked} match their files${checked.unverified ? `, ${checked.unverified} freshness unverified` : ''}${checked.stale ? `, ${checked.stale} stale` : ''}${checked.missing ? `, ${checked.missing} missing` : ''}${checked.lines ? `, ${checked.lines} with lines outside the file` : ''}`,
  });
  phase('metrics', 'start');
  // Links beside the code graph (links.ts); the metrics never count them.
  // Overlap sync package-closure measurement with readLinks's async contractLinks native call while keeping
  // both promises owned by Promise.all so neither can ever surface an unhandled rejection.
  const [linked, measuredExternals] = await Promise.all([
    readLinks(D, root, ctx.files, ctx.previousLinks ?? [], out),
    Promise.resolve().then(() =>
      measurePackages(D, {
        root,
        bases: ctx.chunks.map(c => join(root, c.path)),
        cache: ctx.cache?.settings.enabled ?? true,
        ...(ctx.cache && { home: ctx.cache.home }),
      })
    ),
  ]);
  D.links = linked.links;
  D.unresolvedLinks = linked.unresolved;
  D.externals = measuredExternals;
  computeMetrics(D);
  // computeMetrics measured D.
  const M = D as MeasuredGraph;
  emit(metricsEvent(M));
  const writeStart = performance.now();
  const data = join(out, 'data.json');
  writeGraph(data, M);
  if (tracing)
    trace('write', writeStart, {
      bytes: statSync(data, { throwIfNoEntry: false })?.size,
    });
  // data.json supersedes the checkpoint queries answered from while LSP and the checks ran.
  rmSync(join(out, 'stitched.json'), { force: true });
  const briefs = writeBrief(M, out);
  phase('metrics', 'done', {
    note: `${M.metrics.stats.nodes} nodes, ${M.metrics.stats.edges} weighted edges in ${Object.values(M.metrics.timings).reduce((a, x) => a + x, 0)} ms`,
  });
  wikiPhase(M, ctx);
  return briefs;
}

// The code wiki (wiki.ts) follows the new communities: pages keep their slugs and notes, a refresh passes the files
// it found changed (`ctx.changed`) so their pages' notes go stale. A wiki failure never fails the run.
function wikiPhase(D: GraphData, { out, emit, changed }: RunContext) {
  try {
    const { pages, updated, created, removed } = buildWiki({ D, out, changed });
    emit({ type: 'wiki', pages, updated, created, removed });
  } catch (error) {
    emit({
      type: 'note',
      level: 'warn',
      text: `wiki not updated: ${errorMessage(error).split('\n')[0]}`,
    });
  }
}

export interface PipelineOptions {
  listed?: string[];
  root: string;
  out: string;
  chunksRoot?: string;
  opts: RunOptions;
  emit: Emit;
  signal?: AbortSignal;
  publish?: Publish;
  /** The shared graph cache: on unless `enabled` is false (`--no-cache`). */
  cache?: CacheSettings;
}

// The engine root is settled before any event: the `run` header must stay the log's first line, and the call that
// reads the workspace setting would otherwise be logged ahead of it. A CLI that cannot answer it keeps the default
// root: the run's own contract check (prepareGraphRun) then reports the real cause after the header.
export async function runPipeline(options: PipelineOptions) {
  options.signal?.throwIfAborted();
  const workspaceStart = performance.now();
  const engineRoot = await engineRootFor(options.root).catch(() => null);
  options.signal?.throwIfAborted();
  return withEngineRoot(engineRoot, async () => {
    const workspace = await nativeWorkspaceRoot().catch(() => undefined);
    trace('workspace', workspaceStart);
    options.signal?.throwIfAborted();
    return reportTools(options.emit, () =>
      buildPipeline({ ...options, workspace })
    );
  });
}

async function buildPipeline({
  root,
  out,
  chunksRoot,
  opts,
  emit,
  signal,
  publish,
  workspace,
  listed,
  cache = { enabled: true },
}: PipelineOptions & { workspace: string | undefined }) {
  signal?.throwIfAborted();
  const t0 = Date.now();
  const phase: Phase = (id, state, extra = {}) =>
    emit({ type: 'phase', id, state, ms: Date.now() - t0, ...extra });
  if (
    opts.scopes !== undefined ||
    opts.maxFiles !== undefined ||
    opts.maxDepth !== undefined ||
    opts.partitioned
  )
    opts = { ...opts, scopes: selectedScopes(root, opts) };
  mkdirSync(out, { recursive: true });
  emit({
    type: 'run',
    root,
    name: opts.file ?? root.split('/').pop(),
    out,
    options: opts,
    startedAt: new Date().toISOString(),
    workspace,
  });
  // The per-user registry finds this result for `query <root>` wherever --out put it (registry.ts).
  // Partial fragments (--scope or --max-depth) never register as the default whole-project graph.
  if (!opts.scopes && opts.maxDepth === undefined)
    recordRun(root, out, text => emit({ type: 'note', level: 'warn', text }));
  const contract = await prepareGraphRun();
  signal?.throwIfAborted();
  const listStart = performance.now();
  phase('list', 'start');
  // --exclude / --prod / --max-depth prune matching directories and deeper files everywhere, as ingest does.
  const excludes = effectiveExcludes(opts);
  if (listed)
    emit({ type: 'skeleton', files: listed, page: 1, total: listed.length });
  const files = (
    listed ??
    (await listSelection(root, emit, opts, contract.extensions, signal))
  ).filter(
    p =>
      !matchesExclude(p, excludes) &&
      (opts.maxDepth === undefined || pathDepth(p) <= opts.maxDepth)
  );
  trace('list', listStart);
  phase('list', 'done', { files: files.length });
  signal?.throwIfAborted();
  phase('plan', 'start');
  const {
    snapshots: chunks,
    partitions,
    selected,
    partitionedByPlan,
  } = planBuild(files, {
    whole: opts.whole,
    scopes: opts.scopes,
    partitioned: opts.partitioned,
    maxFiles: opts.maxFiles,
    maxDepth: opts.maxDepth,
    extensions: contract.extensions,
  });
  writeFileAtomicSync(join(out, 'listing.json'), JSON.stringify(files));
  if (opts.file && !chunks.length)
    throw new Error(
      `No graph source file found for ${join(root, opts.file)}. Check that the file exists and its extension has a graph grammar.`
    );
  for (const c of chunks) c.package = manifestName(root, c.path);
  emit({
    type: 'plan',
    chunks: chunks.map(({ id, path, files: n, loose, package: pkg }) => ({
      id,
      path,
      files: n,
      loose,
      package: pkg,
    })),
    whole: opts.whole,
  });
  phase('plan', 'done', { chunks: chunks.length });
  const ctx: RunContext = {
    root,
    out,
    ...(chunksRoot && { chunksRoot }),
    opts,
    emit,
    signal,
    publish,
    files,
    chunks,
    partitions,
    selected,
    partitionedByPlan,
    contract,
    datas: new Map(),
    used: new Set(chunks.map(c => c.id)),
    cache: new RunCache(cache, emit),
  };
  let warmup: Promise<void> | undefined;
  const warmupAbort = new AbortController();
  const onParentAbort = () => warmupAbort.abort(signal?.reason);
  signal?.addEventListener('abort', onParentAbort, { once: true });
  try {
    // The language servers start while the graph is read; the LSP phase then finds them ready.
    if (opts.lsp !== 'off' && contract.lspBatch !== null && !signal?.aborted)
      warmup = warmLanguageServers(
        root,
        chunks.map(c => c.path),
        files,
        warmupAbort.signal
      ).catch(() => undefined);
    phase('graph', 'start', { total: chunks.length });
    const ingestStart = performance.now();
    await buildAll(ctx);
    trace('ingest', ingestStart);
    signal?.throwIfAborted();
    phase('graph', 'done', { built: ctx.datas.size, total: chunks.length });
    if (chunks.length && !ctx.datas.size)
      throw new Error(
        `No chunk was built: ${chunks.map(c => `${c.id}: ${c.error}`).join('; ')}`
      );
    phase('stitch', 'start');
    const stitchStart = performance.now();
    const D = stitchPhase(ctx);
    trace('stitch', stitchStart);
    phase('stitch', 'done', {
      crossImports: D.coverage.crossChunkImports,
      crossCalls: D.coverage.crossChunkCalls,
    });
    signal?.throwIfAborted();
    const briefs = await finishRun(D, ctx, phase, {
      run: opts.lsp !== 'off',
      note: '--lsp off',
    });
    emit({
      type: 'done',
      ms: Date.now() - t0,
      data: join(out, 'data.json'),
      brief: briefs.brief,
      coverage: D.coverage,
      cache: ctx.cache!.summary(),
    });
    return D;
  } finally {
    signal?.removeEventListener('abort', onParentAbort);
    // Never call closeStdioWorker() on single-request abort (would kill concurrent MCP/viewer callers):
    // aborting `signal` / `warmupAbort` cancels only this run's in-flight stdio requests.
    if (warmup) {
      warmupAbort.abort(signal?.reason);
      if (!signal?.aborted) {
        // Detach without blocking build completion on an unneeded warmup request.
        void warmup;
      }
    }
  }
}

// Per-file metrics as columns aligned to one id list, weighted edges as index columns: compact for the stream.
const COLUMNS: (keyof FileMetrics)[] = [
  'pagerank',
  'betweenness',
  'inWeight',
  'outWeight',
  'depth',
  'core',
  'community',
  'cycle',
];
export function metricsEvent(D: MeasuredGraph) {
  const ids = D.files.map(f => f.id);
  const at = new Map(ids.map((id, i) => [id, i]));
  const edges = D.fileEdges.filter(e => at.has(e.source) && at.has(e.target));
  const { cycles, communities, packages, stats, timings, weightRule } =
    D.metrics;
  return {
    type: 'metrics',
    ids,
    weightRule,
    stats,
    timings,
    cycles,
    packages,
    // computeMetrics measured every file.
    columns: Object.fromEntries(
      COLUMNS.map(k => [k, D.files.map(f => f.metrics![k])])
    ),
    edges: {
      source: edges.map(e => at.get(e.source)),
      target: edges.map(e => at.get(e.target)),
      weight: edges.map(e => e.weight),
      test: edges.map(e => (e.test ? 1 : 0)),
    },
    communities: communities.filter(c => c.size > 1),
    coverage: { ...D.coverage },
    callStats: D.callStats,
    verification: D.verification,
  };
}

/** Validates that `file` is a root-relative path inside `root` without parent-directory or symlink escape. */
export function safeRelativeFile(root: string, file: string): string {
  if (!file || file.includes('\0') || isAbsolute(file))
    throw new Error('file must be a relative path inside the run root');
  return safeContainedFile(root, file, 'file').rel;
}

// On-demand AST outline of one file (structureSearch symbols, every page).
export async function astOutline(root: string, file: string) {
  const safe = safeRelativeFile(root, file);
  const pages = await pagedTool('structureSearch', {
    queries: [{ operation: 'symbols', path: join(root, safe) }],
  });
  const error = pages
    .flatMap(p => p.results ?? [])
    .find(r => r?.data?.errorCode)?.data;
  return {
    symbols: rowsOf(pages, 'symbols'),
    error: error ? `${error.errorCode}: ${error.error ?? ''}` : undefined,
  };
}

/** A viewer's question about one symbol. */
export interface LspQuestion {
  file: string;
  symbolName: string;
  line?: number;
  operation: string;
}

// On-demand LSP question about one symbol: callers, callees, references or definition, every page.
export async function lspQuery(
  root: string,
  { file, symbolName, line, operation }: LspQuestion
) {
  const safe = safeRelativeFile(root, file);
  const base = await nativeWorkspaceRoot();
  const pages = await pagedTool('lspSearch', {
    queries: [{ operation, path: join(root, safe), symbolName, line }],
  });
  let unreadable = false;
  const rows = rowsOf<NonNullable<LspData['files']>[number]>(
    pages,
    'files'
  ).flatMap(g =>
    (g.matches ?? []).flatMap(row => {
      const m = lspMatch(row);
      if (!m) {
        unreadable = true;
        return [];
      }
      return [
        {
          path: relative(root, resolve(base, m.path ?? g.path)),
          symbolName: m.symbolName,
          kind: m.kind,
          line: m.line,
          endLine: m.endLine,
          sites: m.sites,
        },
      ];
    })
  );
  const error = pages
    .flatMap(p => p.results ?? [])
    .find(r => r?.data?.errorCode)?.data;
  const notes = [
    ...new Set(
      pages.flatMap(p =>
        (p.results ?? []).flatMap(({ data }) => {
          // lspSearch row data.
          const lsp = data as LspData;
          return [
            ...lspReasons(lsp),
            ...(lsp.reason ? [lsp.reason] : []),
            ...(lsp.warnings ?? []),
          ];
        })
      )
    ),
  ];
  if (unreadable) notes.push('Some language-server matches could not be read.');
  return {
    rows,
    notes,
    error: error ? `${error.errorCode}: ${error.error ?? ''}` : undefined,
  };
}

// Saved events of a finished run, for replay without recomputing.
/**
 * One event as events.jsonl stores it. A `rows` event keeps its chunk, kind, page and row count but not the rows:
 * its chunk's result holds them (chunks/<id>/data.json.gz), and readEvents puts them back, so the log holds the
 * graph's rows once (measured on 3,516 Rust files: 43 of 51 MB of the log were rows).
 */
export function logLine(e: RunEvent) {
  if (e.type !== 'rows' || !Array.isArray(e.rows)) return JSON.stringify(e);
  const { rows, ...rest } = e;
  return JSON.stringify({ ...rest, count: rows.length });
}

// A chunk's rows of one kind as its result holds them, in the shape the `rows` event streamed (root-relative).
function chunkRows(kind: string, d: SectionData, prefix: string) {
  const p = (id: string) => (id.startsWith('pkg:') ? id : prefix + id);
  if (kind === 'files')
    return d.files.map(f => ({
      id: p(f.id),
      language: f.language,
      roles: f.roles ?? [],
    }));
  if (kind === 'symbols')
    return (d.declarations ?? []).map(x => ({
      id: p(x.id),
      file: p(x.file),
      name: x.name,
      kind: x.kind,
      line: x.line,
      endLine: x.endLine,
      exported: x.exported,
    }));
  return (['imports', 'calls'] as const).flatMap(edge =>
    (d[edge] ?? []).flatMap(x =>
      (x.lines?.length ? x.lines : [x.line]).map(line => ({
        edge,
        from: p(x.source),
        to: p(x.target),
        file: p(x.source.split('#')[0]),
        line,
        confidence: x.confidence,
        test: !!x.test,
      }))
    )
  );
}

/**
 * The run's events in order. `rows` events come back with their rows, read from the chunk results: the first page
 * of a chunk and kind carries all of them, its later pages none (a replay shows each chunk's current rows).
 * `{ rows: false }` skips that for readers of the headers and listing only.
 */
export function readEvents(dir: string, { rows = true } = {}) {
  const file = join(dir, 'events.jsonl');
  if (!existsSync(file))
    throw new Error(
      `no events.jsonl in ${dir} (${readdirSync(dir).join(', ')})`
    );
  const events: LoggedRunEvent[] = readFileSync(file, 'utf8')
    .split('\n')
    .filter(Boolean)
    .map(l => JSON.parse(l));
  events.forEach(checkRunHeaders(dir));
  if (!rows) return events;
  const paths = new Map<string, string>();
  const results = new Map<string, SectionData | null>();
  const given = new Set<string>();
  const resultOf = (id: string) => {
    if (!results.has(id)) {
      const gz = join(dir, 'chunks', id, CHUNK_DATA);
      results.set(
        id,
        existsSync(gz)
          ? JSON.parse(gunzipSync(readFileSync(gz)).toString('utf8'))
          : null
      );
    }
    return results.get(id)!;
  };
  for (const e of events) {
    if (e.type === 'plan' && Array.isArray(e.chunks))
      for (const c of e.chunks as { id: string; path: string }[])
        paths.set(c.id, c.path);
    if (e.type === 'chunk-reset' && typeof e.id === 'string')
      for (const k of given) if (k.startsWith(`${e.id}\0`)) given.delete(k);
    if (e.type !== 'rows' || Array.isArray(e.rows)) continue;
    const chunk = String(e.chunk);
    const key = `${chunk}\0${String(e.kind)}`;
    const d = given.has(key) ? null : resultOf(chunk);
    given.add(key);
    const path = paths.get(chunk);
    e.rows =
      d && path !== undefined
        ? chunkRows(String(e.kind), d, prefixOf(path))
        : [];
  }
  return events;
}
