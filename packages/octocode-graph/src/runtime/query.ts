// `octocode-graph query`: saved-graph questions from the shell. The first argument is a result directory, its
// data.json, or a project directory: then the newest saved graph of exactly that root under .octocode/octocode-graph
// (of the current directory or the project) answers, else the newest one the per-user graph registry lists for that
// root (registry.ts: a graph built with --out elsewhere), and stderr names it. A run its live viewer serves answers
// through that server, from the graph it already holds; otherwise the graph is read here. Files edited since the
// graph was written, and directories of graph files whose entries changed (a file added, removed or renamed), are a
// warning in the answer (withStaleness). Those times do not prove freshness; with --refresh the native snapshots and
// source inventory are checked before answering (api.ts openFreshGraph).
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { basename, dirname, join, posix, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { once } from 'node:events';
import { runHeader } from './lib/run-output.ts';
import { absOf, rootOf } from '../ids.ts';
import {
  formatResult,
  HINT,
  runQuery,
  type QueryData,
  type QueryResult,
} from './query-api.ts';
import { plural } from './query-ops.ts';
import { postServer, serverOf, ServedError } from './lib/served.ts';
import { graphCli, graphCommand, shellArg } from './invocation.ts';
import { canonicalDir, registeredRuns, registryHome } from './registry.ts';
import { withSearchIndex } from './search-sidecar.ts';
import { errorMessage, isRecord } from './lib.ts';
import { withProvider } from './search-provider.ts';
import type { SavedGraph } from './api.ts';
import { mapDelivery } from './query-delivery.ts';
export * from './query-api.ts';

/** Where builds put their results by default (lib/run-output.ts `freshOut`), relative to the workspace. */
const RUNS = join('.octocode', 'octocode-graph');

const isFile = (p: string) =>
  statSync(p, { throwIfNoEntry: false })?.isFile() ?? false;

/** The graph a result directory answers from: data.json, else the stitched checkpoint of a run still finishing. */
function resultGraph(dir: string) {
  const final = join(dir, 'data.json');
  const checkpoint = join(dir, 'stitched.json');
  if (isFile(final)) return final;
  return isFile(checkpoint) ? checkpoint : null;
}

/** The project root a saved run was built from: its events.jsonl header, the first line. */
function runRoot(dir: string) {
  const header = runHeader(dir);
  // A selected or depth-limited fragment must never silently replace a whole-project answer.
  if (header?.options?.scopes || header?.options?.maxDepth !== undefined)
    return null;
  const root = header?.root;
  return typeof root === 'string' ? root : null;
}

const subdirs = (place: string) => {
  try {
    return readdirSync(place).map(name => join(place, name));
  } catch {
    return [];
  }
};

// The newest of these result directories holding a graph whose run was built from `root` (its events header names
// it, under any spelling of the same directory): a registry entry never answers for another root.
function newestOf(dirs: string[], root: string) {
  const want = canonicalDir(root);
  const runs = dirs.flatMap(dir => {
    let graph = resultGraph(dir);
    const from = graph && runRoot(dir);
    if (!graph || !from || canonicalDir(from) !== want) return [];
    let st = statSync(graph, { throwIfNoEntry: false });
    if (!st && basename(graph) === 'stitched.json') {
      graph = join(dir, 'data.json');
      st = statSync(graph, { throwIfNoEntry: false });
    }
    if (!st) return [];
    return [{ dir, graph, mtime: st.mtimeMs }];
  });
  return runs.toSorted((a, b) => b.mtime - a.mtime)[0];
}

/** The newest saved graph of exactly `root`: the default places first, then the graph registry; or why there is none. */
function newestRun(root: string, home: string) {
  const places = [...new Set([resolve(RUNS), join(root, RUNS)])];
  const local = newestOf(places.flatMap(subdirs), root);
  if (local) return { ...local, registered: false };
  const registered = newestOf(registeredRuns(root, home), root);
  if (registered) return { ...registered, registered: true };
  throw new Error(
    `no saved graph of ${root} in ${places.join(' or ')} or the graph registry (${home}): build one with ${graphCli(`build ${shellArg(root)}`)}`
  );
}

/** The graph a path names: its file, the run it came from when one was chosen, and whether the registry named it. */
export interface FoundGraph {
  path: string;
  chosen: string | null;
  registered?: boolean;
}

/**
 * The graph file to load for the first argument, and the run it came from when one was chosen. `home`: the graph
 * registry consulted for a project directory (registry.ts registryHome).
 */
export function graphPath(arg: string, home = registryHome()): FoundGraph {
  const p = resolve(arg);
  const s = statSync(p, { throwIfNoEntry: false });
  // A path that names nothing is refused: its parent directory is never read in its place.
  if (!s)
    throw new Error(
      `no graph at ${p}: name a result directory, its data.json or a project directory, or build one with ${graphCli(`build ${shellArg(p)}`)}`
    );
  if (!s.isDirectory()) return { path: p, chosen: null };
  const own = resultGraph(p);
  if (own) return { path: own, chosen: null };
  const run = newestRun(p, home);
  return { path: run.graph, chosen: run.dir, registered: run.registered };
}

// What only a result directory holds: its event log, graph, checkpoint or the record of the viewer serving it.
const RUN_FILES = ['events.jsonl', 'data.json', 'stitched.json', 'server.json'];

/**
 * The result directory a path names: a result directory itself (any run file, even before its graph is written),
 * the directory of a graph file, or the newest saved graph of a project directory (graphPath).
 */
export function resultDir(arg: string, home = registryHome()) {
  const p = resolve(arg);
  if (RUN_FILES.some(name => isFile(join(p, name)))) return p;
  const found = graphPath(p, home);
  return found.chosen ?? dirname(found.path);
}

/** A graph file that could not be read as one: the CLI reports it as a usage error. */
export class GraphFileError extends Error {}

// An observation belongs to one export digest. Refreshing its directory would
// silently replace the requested evidence with a different graph.
export function assertRefreshableExport(path: string, data: QueryData) {
  if (
    data.enrichment ||
    !['data.json', 'stitched.json'].includes(basename(path))
  )
    throw new GraphFileError(
      'Cannot refresh a saved export in place. Refresh the original run and enrich a new export with matching artifacts.'
    );
}

function readGraphBytes(path: string): { path: string; raw: Buffer } {
  try {
    return { path, raw: readFileSync(path) };
  } catch (error) {
    if (
      basename(path) === 'stitched.json' &&
      error instanceof Error &&
      'code' in error &&
      error.code === 'ENOENT'
    ) {
      const replacement = join(dirname(path), 'data.json');
      if (isFile(replacement)) {
        return { path: replacement, raw: readFileSync(replacement) };
      }
    }
    throw error;
  }
}

function statGraphMtime(graph: string): number {
  const st = statSync(graph, { throwIfNoEntry: false });
  if (st) return st.mtimeMs;
  if (basename(graph) === 'stitched.json') {
    const replacement = join(dirname(graph), 'data.json');
    const rep = statSync(replacement, { throwIfNoEntry: false });
    if (rep) return rep.mtimeMs;
  }
  return statSync(graph).mtimeMs;
}

/**
 * A saved graph file read and indexed for queries. A file that is not JSON, or not a graph object, is a
 * GraphFileError naming it. data.json is this package's own output: the query engine tolerates any missing field.
 */
export function readGraphFile(path: string, bytes?: Buffer): QueryData {
  let effectivePath = path;
  let raw: Buffer;
  let data: unknown;
  try {
    if (bytes) {
      raw = bytes;
    } else {
      const loaded = readGraphBytes(path);
      effectivePath = loaded.path;
      raw = loaded.raw;
    }
    data = JSON.parse(raw.toString('utf8'));
  } catch (error) {
    throw new GraphFileError(
      `${path} is not a saved graph (a data.json written by build): ${errorMessage(error)}`
    );
  }
  if (!isRecord(data))
    throw new GraphFileError(
      `${path} is not a saved graph (a data.json written by build): it holds no JSON object`
    );
  return withSearchIndex(data, effectivePath, { initialBytes: raw });
}

// The graph's own source files with their absolute paths: package nodes name no file.
const graphFiles = (D: QueryData) => {
  const root = rootOf(D);
  return root
    ? (D.files ?? []).flatMap(f =>
        f.kind === 'package' ? [] : [{ id: f.id, abs: absOf(root, f.id) }]
      )
    : [];
};

const changedAfter = (path: string, written: number) => {
  const s = statSync(path, { throwIfNoEntry: false });
  return !s || s.mtimeMs > written;
};

/** A conservative signal of edits to indexed files, never a proof of current content or source inventory. */
export function editedSince(D: QueryData, graph: string) {
  const written = statGraphMtime(graph);
  return graphFiles(D).flatMap(f =>
    changedAfter(f.abs, written) ? [f.id] : []
  );
}

/** What disk shows changed since a saved graph was written: files edited or missing, and directories of graph files. */
export interface SourceChanges {
  /** Graph files modified after the graph was written, or gone (editedSince). */
  files: string[];
  /** Root-relative directories holding graph files whose entries changed since then (`.`: the root). */
  dirs: string[];
}

/**
 * Graph files edited or missing, and directories holding graph files whose own modification time is newer than the
 * graph: adding, removing or renaming an entry updates it, which file times alone miss. Still never a proof of
 * freshness: resolver inputs elsewhere and edits preserving timestamps need the --refresh check.
 */
export function sourceChanges(D: QueryData, graph: string): SourceChanges {
  const written = statGraphMtime(graph);
  const root = rootOf(D);
  const dirs = [...new Set(graphFiles(D).map(f => posix.dirname(f.id)))];
  return {
    files: editedSince(D, graph),
    dirs: dirs.filter(dir => changedAfter(absOf(root, dir), written)).sort(),
  };
}

/**
 * An answer with what disk shows changed since the graph was written. Graph files changed or missing: every one
 * listed (`staleFiles`) and a warning naming the first. Otherwise directories of graph files whose entries changed:
 * every one listed (`changedDirs`) and a warning naming the first. `freshness` states the status on every answer;
 * only those warnings put it in the text, so a quiet graph's answers carry no constant line. The CLI, MCP and the
 * live viewer add it the same way.
 */
export function withStaleness(
  r: QueryResult,
  { files: edited, dirs }: SourceChanges,
  checked = false
): QueryResult {
  const guidance = r.scope.revision
    ? 'refresh the original run and enrich a new export with matching artifacts'
    : 'use --refresh (query_graph refresh: true) before relying on current code';
  const moved = !checked && !edited.length && dirs.length ? dirs : [];
  const warning = edited.length
    ? `${plural(edited.length, 'graph file')} changed or missing since this graph was written (first: ${edited[0]}); ${guidance}`
    : moved.length
      ? `${moved.length} ${moved.length === 1 ? 'directory' : 'directories'} holding graph files changed entries since this graph was written (first: ${moved[0]}): a file may have been added, removed or renamed; ${guidance}`
      : null;
  const note = `Source freshness is unverified: modification times of indexed files do not detect new files, resolver-input changes or edits preserving timestamps; ${guidance}`;
  return mapDelivery(r, full => {
    const warnings = (
      Array.isArray(full.warnings) ? (full.warnings as string[]) : []
    ).filter(w => !w.startsWith('Source freshness is unverified:'));
    return {
      ...full,
      freshness: {
        status: edited.length ? 'stale' : checked ? 'checked' : 'unverified',
        basis: checked
          ? 'native-snapshots-and-inventory'
          : 'indexed-file-mtime',
        ...(!checked && !edited.length ? { note } : {}),
      },
      ...(edited.length ? { staleFiles: edited } : {}),
      ...(moved.length ? { changedDirs: moved } : {}),
      warnings: [...new Set([...(warning ? [warning] : []), ...warnings])],
    };
  });
}

const usage = (
  cli = graphCommand()
) => `usage: ${cli} query <result-dir|data.json|project-dir> ("<query>" | --stdin) [--json] [--refresh]
  Start with overview for entry points or search <name> for a target. Follow with community <id> or about <file|symbol>.
  Natural phrasing is read as one exact query and shown as "read as:" (callers of x, a typo, top pr).
  A project directory selects its newest saved graph under .octocode/octocode-graph, else the newest the
  per-user graph registry lists for it (a build with --out elsewhere); stderr names it. A run its viewer
  serves (${cli} serve) is answered by that server. Plain queries state unverified source freshness in --json
  and warn when a graph file or its directory changed since the build; --refresh checks the native snapshots and
  source inventory first (unchanged: no chunks rebuilt).
  Follow next.query until absent to read every evidence page. --tokens N sets the approximate JSON token budget.
  --stdin answers one query per line from one load; --json writes one result per line.
  ${HINT}
`;

// How this process answers: through the live viewer that serves the run (it holds the graph loaded), else from the
// graph read once here (or already opened by --refresh). A viewer that cannot be reached, or refuses, falls back to
// the local read.
async function answerer(
  path: string,
  opened: SavedGraph | null
): Promise<(q: string) => Promise<QueryResult>> {
  let local: ((q: string) => QueryResult) | null = opened
    ? q => opened.query(q)
    : null;
  const read = () => {
    const D = readGraphFile(path);
    const changes = sourceChanges(D, path);
    return (q: string) => withStaleness(runQuery(D, q), changes);
  };
  let server =
    opened || basename(path) !== 'data.json' ? null : serverOf(dirname(path));
  return async q => {
    if (server)
      try {
        return (await postServer(server, '/query', {
          query: q,
        })) as unknown as QueryResult;
      } catch (error) {
        if (!(error instanceof ServedError)) throw error;
        process.stderr.write(
          `octocode-graph query: ${error.message}; reading the graph here\n`
        );
        server = null;
      }
    local ??= read();
    // search --provider: the configured classification provider reranks the best rows (search-provider.ts).
    return withProvider(local(q));
  };
}

// Before answering with --refresh: graph files edited since the graph was written are refreshed first (only the
// chunks holding them rebuild); a refresh that fails leaves the graph as written, and every answer still warns.
async function freshened(graph: FoundGraph) {
  const { openFreshGraph } = await import('./api.ts');
  try {
    const opened = await openFreshGraph(graph.path);
    const r = opened.refreshed;
    if (r)
      process.stderr.write(
        `octocode-graph query: refreshed ${plural(r.changed?.length ?? 0, 'changed file')}, ${plural(r.added?.length ?? 0, 'added file')} and ${plural(r.removed?.length ?? 0, 'removed file')} (rebuilt chunks: ${(r.chunks ?? []).join(', ') || 'none'}) in ${(r.ms / 1000).toFixed(1)} s before answering\n`
      );
    return opened;
  } catch (error) {
    process.stderr.write(
      `octocode-graph query: --refresh failed: ${error instanceof Error ? error.message : String(error)}; answering from the graph as written\n`
    );
    return null;
  }
}

const FLAGS = new Set(['--json', '--stdin', '--refresh']);

export async function main(argv: string[]) {
  const json = argv.includes('--json');
  const stdin = argv.includes('--stdin');
  const refresh = argv.includes('--refresh');
  const rest = argv.filter(a => !FLAGS.has(a));
  const help = argv.includes('--help') || argv.includes('-h');
  if ((stdin ? rest.length !== 1 : rest.length < 2) || help) {
    (help ? process.stdout : process.stderr).write(usage());
    process.exitCode = help ? 0 : 2;
    return;
  }
  let graph: FoundGraph;
  try {
    graph = graphPath(rest[0]);
  } catch (error) {
    process.stderr.write(
      `octocode-graph query: ${error instanceof Error ? error.message : String(error)}\n`
    );
    process.exitCode = 2;
    return;
  }
  if (graph.chosen)
    process.stderr.write(
      `octocode-graph query: answering from ${graph.chosen} (${graph.registered ? `registered for ${resolve(rest[0])}, ` : ''}written ${statSync(graph.path).mtime.toISOString()})\n`
    );
  const ask = await answerer(
    graph.path,
    refresh ? await freshened(graph) : null
  );
  const queries = stdin
    ? createInterface({ input: process.stdin, crlfDelay: Infinity })
    : [rest.slice(1).join(' ')];
  for await (const query of queries) {
    if (stdin && !query.trim()) continue;
    let r: QueryResult;
    try {
      r = await ask(query);
    } catch (error) {
      if (!(error instanceof GraphFileError)) throw error;
      process.stderr.write(`octocode-graph query: ${error.message}\n`);
      process.exitCode = 2;
      return;
    }
    if (
      !process.stdout.write(`${json ? JSON.stringify(r) : formatResult(r)}\n`)
    )
      await once(process.stdout, 'drain');
    // A query error, or a rule the query states was broken (reach --forbid): CI fails on either.
    if (!r.ok || r.failed) process.exitCode = 1;
  }
}
