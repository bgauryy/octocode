// The saved-graph API, the one implementation behind the CLI commands (build, refresh, query, diff), the MCP
// channel and library callers: build a stitched graph with the native engine, refresh it after edits, open it and
// ask it questions, and compare two of its states.
import { closeSync, openSync, statSync, writeSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { diffGraphs, type GraphDiff } from './diff.ts';
import { defaults, logLine, readEvents, runPipeline } from './pipeline.ts';
import {
  assertRefreshableExport,
  editedSince,
  graphPath,
  readGraphFile,
  resultDir,
  runQuery,
  sourceChanges,
  withStaleness,
  type QueryResult,
} from './query.ts';
import { graphCli, shellArg } from './invocation.ts';
import type { WorkspaceExternals } from './workspace-scope.ts';
import type { QueryData } from './query-index.ts';
import { refreshRun } from './refresh.ts';
import { graphInput, lspMode } from './lib/run-options.ts';
import { canonicalDir } from './registry.ts';
import { beginRun, freshOut, runHeader } from './lib/run-output.ts';
import { withOutLock } from './out-lock.ts';
import { postServer, serverOf, type ServerAnswer } from './lib/served.ts';
import type {
  RefreshedPayload,
  RunEvent,
  RunOptions,
  StoppedLanguage,
} from './types.ts';
import type { CacheEvent } from './graph-cache.ts';

export interface BuildOptions extends Partial<Omit<RunOptions, 'file'>> {
  /** A new result directory; default: a fresh one under ./.octocode/octocode-graph. */
  out?: string;
  /** Reuse a previous selection for this root and add the requested scopes in a new result. */
  extend?: string;
  /** Each event as the build writes it to events.jsonl (phases, chunks, tool calls). */
  onEvent?: (event: RunEvent) => void;
  /** Abort signal to stop scheduling new build work. */
  signal?: AbortSignal;
  /** false: neither read nor write the shared graph cache (graph-cache.ts). Default true. */
  cache?: boolean;
}

/** The shared graph cache's hits and misses in one run: chunks, and LSP answers per declaration. */
export interface CacheSummary {
  enabled: boolean;
  chunks: { hit: number; miss: number };
  lsp: { hit: number; miss: number };
}

export interface BuildSummary {
  out: string;
  ms: number;
  files: number;
  imports: number;
  calls: number;
  scopes?: string[];
  bindingScope?: 'repository' | 'partitioned';
  prod?: boolean;
  maxDepth?: number;
  chunks?: number;
  built?: number;
  crossChunkImports?: number;
  crossChunkCalls?: number;
  lsp: string;
  /** Languages whose LSP probing stopped after a systemic failure, with the action that fixes it (lsp.ts). */
  lspStopped?: StoppedLanguage[];
  brief: string;
  /** The enclosing workspaces whose packages this build treated as externals, and the build that stitches them. */
  workspaceExternals?: WorkspaceExternals[];
  /** What the shared graph cache answered (each lookup is a `cache` event in events.jsonl, with why it missed). */
  cache?: CacheSummary;
}

const EVENT_LOG_FLUSH_BYTES = 64 * 1024;

/**
 * Buffered append-only writer for `events.jsonl` backed by a single persistent file descriptor.
 * Keeps `open`/`write`/`close` syscalls to a minimum while guaranteeing `run`/`done`/`refreshed`
 * milestones and clean or failing teardown flush every line to disk.
 */
export function eventLogWriter(filePath: string) {
  let fd: number | undefined;
  let chunks: string[] = [];
  let bufferedBytes = 0;
  let closed = false;

  const flush = () => {
    if (bufferedBytes === 0) return;
    if (fd === undefined) fd = openSync(filePath, 'a');
    const buf = Buffer.from(chunks.join(''), 'utf8');
    let offset = 0;
    try {
      while (offset < buf.length) {
        const written = writeSync(fd, buf, offset, buf.length - offset);
        if (written <= 0)
          throw new Error(`Short write to event log: ${filePath}`);
        offset += written;
      }
      chunks = [];
      bufferedBytes = 0;
    } catch (error) {
      if (offset > 0) {
        chunks = [buf.subarray(offset).toString('utf8')];
        bufferedBytes = buf.length - offset;
      }
      throw error;
    }
  };

  return {
    append(line: string, immediate = false) {
      if (closed) return;
      chunks.push(line);
      bufferedBytes += Buffer.byteLength(line);
      if (immediate || bufferedBytes >= EVENT_LOG_FLUSH_BYTES) flush();
    },
    flush,
    close() {
      if (closed) return;
      closed = true;
      try {
        flush();
      } finally {
        if (fd !== undefined) {
          const toClose = fd;
          fd = undefined;
          closeSync(toClose);
        }
      }
    },
  };
}

export async function withEventLog<T>(
  log: ReturnType<typeof eventLogWriter>,
  task: () => Promise<T>
): Promise<T> {
  let result: T;
  try {
    result = await task();
  } catch (error) {
    try {
      log.close();
    } catch {
      /* preserve the primary failure from task */
    }
    throw error;
  }
  log.close();
  return result;
}

/** Build the stitched graph of a file or directory into a new result directory. */
export async function buildGraph(
  path: string,
  options: BuildOptions = {}
): Promise<BuildSummary> {
  const input = resolve(path);
  const { root, file } = graphInput(input);
  if (options.extend !== undefined) {
    const header = runHeader(options.extend);
    const prior = header?.options;
    if (
      typeof header?.root !== 'string' ||
      canonicalDir(header.root) !== canonicalDir(root) ||
      !Array.isArray(prior?.scopes) ||
      !prior.scopes.length
    )
      throw new Error(
        '--extend requires a saved scoped build of the same project root'
      );
    if (!options.scopes?.length)
      throw new Error(
        'To extend a graph, select at least one additional source directory.'
      );
    options = {
      ...options,
      scopes: [...prior.scopes, ...options.scopes],
      exclude: options.exclude?.length ? options.exclude : prior.exclude,
      prod: options.prod ?? prior.prod,
      maxFiles: options.maxFiles ?? prior.maxFiles,
      maxDepth: options.maxDepth ?? prior.maxDepth,
    };
  }
  const out = options.out ? resolve(options.out) : freshOut(input);
  const base = defaults();
  const opts: RunOptions = {
    jobs: options.jobs ?? base.jobs,
    ingestJobs: options.ingestJobs ?? base.ingestJobs,
    lsp: lspMode(options.lsp ?? base.lsp),
    whole: options.whole ?? false,
    ...(options.partitioned !== undefined && {
      partitioned: options.partitioned,
    }),
    ...(options.prod && { prod: true }),
    exclude: options.exclude ?? [],
    ...(file && { file }),
    ...(options.scopes !== undefined && { scopes: options.scopes }),
    ...(options.maxFiles !== undefined && { maxFiles: options.maxFiles }),
    ...(options.maxDepth !== undefined && { maxDepth: options.maxDepth }),
  };
  options.signal?.throwIfAborted();
  beginRun(out);
  const t0 = Date.now();
  let seq = 0;
  let cache: CacheSummary | undefined;
  const log = eventLogWriter(join(out, 'events.jsonl'));
  const emit = (event: RunEvent) => {
    log.append(
      `${logLine({ seq: seq++, t: Date.now() - t0, ...event })}\n`,
      event.type === 'run' || event.type === 'done'
    );
    // The `done` event carries the cache summary (pipeline.ts).
    if (event.type === 'done') cache = event.cache as CacheSummary | undefined;
    options.onEvent?.(event);
  };
  const D = await withOutLock(out, () =>
    withEventLog(log, () =>
      runPipeline({
        root,
        out,
        opts,
        emit,
        ...(options.signal && { signal: options.signal }),
        cache: { enabled: options.cache !== false },
      })
    )
  );
  return {
    out,
    ms: Date.now() - t0,
    ...(D.coverage.scopes && { scopes: D.coverage.scopes }),
    ...(D.coverage.bindingScope && { bindingScope: D.coverage.bindingScope }),
    ...(D.coverage.prod && { prod: true }),
    ...(D.coverage.maxDepth !== undefined && { maxDepth: D.coverage.maxDepth }),
    files: D.coverage.files,
    imports: D.coverage.imports,
    calls: D.coverage.calls,
    chunks: D.coverage.chunks,
    built: D.coverage.built,
    crossChunkImports: D.coverage.crossChunkImports,
    crossChunkCalls: D.coverage.crossChunkCalls,
    lsp: D.callStats?.lsp ?? 'off',
    ...(D.callStats?.stopped?.length && { lspStopped: D.callStats.stopped }),
    brief: join(out, 'brief.txt'),
    ...(D.coverage.workspaceExternals && {
      workspaceExternals: D.coverage.workspaceExternals,
    }),
    ...(cache && { cache }),
  };
}

/** A `cache` event as one line: scope, id, hit or miss, and the first key part that differs from the nearest entry. */
export function explainCacheEvent(e: CacheEvent) {
  const counts =
    e.scope === 'lsp' ? ` (${e.hits ?? 0} hit, ${e.misses ?? 0} miss)` : '';
  return `cache ${e.scope} ${e.id} ${e.state}${counts}${e.reason ? `: ${e.reason.part} ${e.reason.detail}` : ''}`;
}

export interface RefreshOptions {
  lsp?: RunOptions['lsp'];
  onEvent?: (event: RunEvent) => void;
  signal?: AbortSignal;
  /** false: neither read nor write the shared graph cache. Default true. */
  cache?: boolean;
}

/** What a refresh did: its `refreshed` event (rebuilt chunk ids; files changed, added and removed) and its time. */
export interface RefreshSummary extends RefreshedPayload {
  out: string;
  /** The chunk plan changed (a manifest came or went), so every chunk was planned again. */
  plan?: boolean;
}

/**
 * Bring a saved run up to date after edits: only the chunks holding a change are rebuilt, then the whole graph is
 * stitched, checked and measured again. The replaced graph stays as previous.json (`diffGraphs`), and the events
 * append to events.jsonl, continuing its sequence. A run a live viewer serves refreshes through that viewer
 * (`options` then come from the viewer's run). `dir` is a result directory, or a project directory: its newest
 * saved graph (openGraph).
 */
export async function refreshGraph(
  dir: string,
  options: RefreshOptions = {}
): Promise<RefreshSummary> {
  const out = resultDir(dir);
  const t0 = Date.now();
  // A run a live viewer serves is that viewer's to write: it refreshes, and its page follows.
  const viewer = serverOf(out);
  if (viewer) {
    const { ok: _ok, ...summary } = (await postServer(
      viewer,
      '/refresh',
      {}
    )) as ServerAnswer & RefreshSummary;
    return { ...summary, out, ms: Date.now() - t0 };
  }
  return withOutLock(out, async () => {
    const events = readEvents(out, { rows: false });
    const root = events.findLast(e => e.type === 'run')?.root;
    if (typeof root !== 'string')
      throw new Error(`the event log in ${out} names no run root`);
    const last = events.at(-1);
    let seq = (last?.seq ?? -1) + 1;
    // Continue the saved timeline: `t` counts from the original run's start.
    const start = Date.now() - (last?.t ?? 0);
    let refreshed: RunEvent | undefined;
    const log = eventLogWriter(join(out, 'events.jsonl'));
    const emit = (event: RunEvent) => {
      log.append(
        `${logLine({ seq: seq++, t: Date.now() - start, ...event })}\n`,
        event.type === 'run' || event.type === 'refreshed'
      );
      if (event.type === 'refreshed') refreshed = event;
      options.onEvent?.(event);
    };
    const opts = options.lsp === undefined ? {} : { lsp: lspMode(options.lsp) };
    await withEventLog(log, () =>
      refreshRun({
        events,
        root,
        out,
        opts,
        emit,
        ...(options.signal && { signal: options.signal }),
        cache: { enabled: options.cache !== false },
      })
    );
    // refreshRun always ends with its `refreshed` event.
    const { type: _type, ...summary } = refreshed as RunEvent & RefreshSummary;
    return { ...summary, out, ms: Date.now() - t0 };
  });
}

export interface SavedGraph {
  /** The graph file read (data.json, or stitched.json while a run finishes). */
  path: string;
  /** The result directory chosen for a project directory, else null. */
  run: string | null;
  data: QueryData;
  /** Graph files changed or missing since the graph was written: rebuild or refresh before trusting their edges. */
  edited: string[];
  query(text: string): QueryResult;
  /** What changed structurally from `before` (another saved graph, or its path) to this graph. */
  diffFrom(before: SavedGraph | string): GraphDiff;
}

/**
 * Open a saved graph: a result directory, its data.json, or a project directory (its newest saved graph under
 * .octocode/octocode-graph, else the newest the per-user graph registry lists for it). One load answers any number
 * of queries.
 */
export function openGraph(path: string): SavedGraph {
  const found = graphPath(path);
  const data = readGraphFile(found.path);
  return {
    path: found.path,
    run: found.chosen,
    data,
    edited: editedSince(data, found.path),
    query: text =>
      withStaleness(runQuery(data, text), sourceChanges(data, found.path)),
    diffFrom: before =>
      diffGraphs(
        typeof before === 'string' ? openGraph(before).data : before.data,
        data
      ),
  };
}

/** A saved graph opened after its edits were refreshed, and that refresh (null: nothing had changed). */
export interface FreshGraph extends SavedGraph {
  refreshed: RefreshSummary | null;
}

/**
 * Open a saved graph after checking the native snapshots and current source inventory. Modification times alone
 * cannot prove freshness: new files, resolver inputs and edits that retain their timestamp must be checked too.
 * The refresh detector reuses unchanged chunks; `refreshed` is null when that check found no code changes.
 */
export async function openFreshGraph(
  path: string,
  options: RefreshOptions = {}
): Promise<FreshGraph> {
  const opened = openGraph(path);
  assertRefreshableExport(opened.path, opened.data);
  const out = opened.run ?? dirname(opened.path);
  const refreshed = await refreshGraph(out, options);
  const changed =
    refreshed.plan ||
    refreshed.chunks?.length ||
    refreshed.changed?.length ||
    refreshed.added?.length ||
    refreshed.removed?.length;
  const fresh = openGraph(out);
  return {
    ...fresh,
    run: opened.run,
    refreshed: changed ? refreshed : null,
    query: text =>
      withStaleness(
        runQuery(fresh.data, text),
        sourceChanges(fresh.data, fresh.path),
        true
      ),
  };
}

/** The graph a run's last refresh replaced, kept as previous.json, opened like any saved graph. */
export function previousGraph(dir: string): SavedGraph {
  const out = resultDir(dir);
  const file = join(out, 'previous.json');
  if (!statSync(file, { throwIfNoEntry: false })?.isFile())
    throw new Error(
      `no ${file}: refresh the result once (${graphCli(`refresh ${shellArg(out)}`)}) or compare two graphs`
    );
  return openGraph(file);
}
