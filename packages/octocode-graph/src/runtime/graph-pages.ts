import { posix, relative, resolve, sep } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { fileOf } from '../ids.ts';
import { isInteger, isRecord, octocode } from './lib.ts';
import { readResponse } from './tools.ts';
import type {
  CollectionSchema,
  ToolData,
  ToolReply,
  ToolResult,
} from './tools.ts';
import type {
  GraphBuildDataGraph,
  GraphBuildQuery,
  GraphQueryData,
  GraphQueryQuery,
} from '../contract.generated.js';

// Bulk walks save evidence to disk. The page budget bounds each reply and every continuation is consumed.
// Each page costs a fixed round trip (about 0.27 s measured on a 322-file Rust crate) on top of the walk, so
// large pages are faster: a 4.3 MB witness walk took 3.4 s at 1M chars and 2.3 s in one page. 8M chars keep a
// page within the warm server's reply limit even when every character takes four bytes.
export const RESPONSE_CHARS = 8_000_000;

/** The fields of a graphQuery row's data this package reads, as the contract types them. */
type GraphQueryFields = Pick<
  GraphQueryData,
  | 'error'
  | 'errorCode'
  | 'errorClass'
  | 'graph'
  | 'fresh'
  | 'analysisCurrent'
  | 'pagination'
  | 'next'
  | 'summary'
  | 'baseline'
  | 'from'
  | 'isPartial'
  | 'partialReasons'
>;

/** One page of a graphQuery row's data. Each operation states its rows' fields; `Row` names the ones a caller reads. */
export type GraphPage<Row = unknown> = GraphQueryFields & {
  rows?: Row[];
  [field: string]: unknown;
};

/** A graphQuery row read to its end: the first page's data with every row in `rows` and no `pagination` or `next`. */
export type GraphAnswer<Row = unknown> = GraphPage<Row> & { rows: Row[] };

/** A published graphBuild snapshot: the contract's row data, with the counts every build states (left open there). */
export type BuiltGraph = GraphBuildDataGraph & {
  counts: {
    nodes: number;
    edges: number;
    nodesByKind?: Record<string, number>;
    edgesByKind?: Record<string, number>;
  };
};

/** Runs one graph tool call; `onStderr` receives the progress lines graphBuild prints. */
export type GraphRun = (
  tool: string,
  input: unknown,
  options?: { onStderr?: (line: string) => void; signal?: AbortSignal }
) => Promise<unknown>;

// The row data of a graphBuild or graphQuery response; a tool error rejects with its code and message, so a caller
// can match `scopeTooBroad` or a tree that changed during the build.
export function dataOf(
  tool: string,
  response: { results?: ToolResult[] } | undefined
): ToolData {
  const data = response?.results?.[0]?.data;
  if (!data)
    throw new Error(
      `${tool}: no result row in ${JSON.stringify(response).slice(0, 300)}`
    );
  if (data.errorCode || data.error)
    throw new Error(
      `${tool} ${data.errorCode ?? 'error'}: ${data.error ?? JSON.stringify(data)}`
    );
  return data;
}

// One graph tool call through the CLI's generated tool command (`octocode-mcp graphQuery --json '<envelope>'`).
// A fresh query carries the response budget; a continuation is the tool's own input, sent unchanged.
export const graphCall: GraphRun = (tool, input, { onStderr, signal } = {}) =>
  octocode([tool, '--json', JSON.stringify(input)], {
    partial: true,
    onStderr,
    signal,
  });
export const envelope = <Row>(row: Row) => ({
  queries: [row],
  responseChars: RESPONSE_CHARS,
});

// The rows a graphQuery row holds in all: `pagination.total` (stated only when exact), which a complete single
// page omits (its rows are then the whole answer). `more`: the reply carries a `next`, so its rows are not all.
export function totalOf(
  data: Pick<GraphPage, 'pagination' | 'rows'>,
  more = false
) {
  const total =
    data.pagination?.total ?? (more ? undefined : data.rows?.length);
  return Number.isInteger(total) ? total : undefined;
}

// A build's stderr progress notes (`# graphBuild: parsed 120/400 files`) reach `onProgress` without the note mark and tool prefix.
export async function graphBuild(
  row: GraphBuildQuery,
  {
    run = graphCall,
    onProgress,
    signal,
  }: {
    run?: GraphRun;
    onProgress?: (line: string) => void;
    signal?: AbortSignal;
  } = {}
) {
  const onStderr = onProgress
    ? (line: string) => onProgress(line.replace(/^# graphBuild: /, ''))
    : undefined;
  let input: unknown = envelope(row);
  for (;;) {
    signal?.throwIfAborted();
    const response = await readResponse('graphBuild', input, {
      run: (tool, args) => run(tool, args, { onStderr, signal }),
    });
    // graphBuild row data (the contract's GraphBuildData): dataOf has refused an error row; `graph` is checked below.
    const data = dataOf('graphBuild', {
      results: response.results.slice(-1),
    }) as BuiltGraph;
    const next = data.next?.expandScan;
    if (next?.tool === 'graphBuild' && next.input) {
      input = next.input;
      continue;
    }
    if (!data.graph)
      throw new Error(
        'graphBuild returned no published snapshot or resume continuation'
      );
    return data;
  }
}

/** The node fields a graph page states once when every row shares them. */
const SHARED_NODE_FIELDS = ['kind', 'language'] as const;

/**
 * Each row as the engine knows it: a node field the page stated once (no row states it) back on every row, and a
 * symbol node's file and name, which its id (`file#name`, a member `file#Parent.name`) names, as `path` and
 * `symbolName` where the row leaves them to the id.
 */
function restoreRows(data: GraphPage) {
  const rows = (data.rows ?? []).filter(isRecord);
  for (const field of SHARED_NODE_FIELDS) {
    const shared = data[field];
    if (shared === undefined || rows.some(row => field in row)) continue;
    for (const row of rows) row[field] = shared;
  }
  for (const row of rows) {
    if (typeof row.id !== 'string' || !row.id.includes('#')) continue;
    const member = row.id.slice(row.id.indexOf('#') + 1);
    row.path ??= fileOf(row.id);
    row.symbolName ??= member.split('.').pop() ?? member;
  }
}

// A graph answer names every file and directory from the workspace root, as every tool does: each `path`, each
// reference field that holds a file or directory, and each `path:line` mention. This skill keys files by their
// snapshot key, relative to the snapshot's root (`graph.root`). Each `path` and mention is restated in that key
// space, in place (a config file above the root as `../package.json`), and so is every reference under the root;
// file-qualified symbol ids keep their suffix. Package keys and finding ids stay intact.
// Executable continuations and related calls keep their original arguments.
const REFERENCE_FIELDS = new Set([
  'id',
  'subject',
  'from',
  'to',
  'target',
  'members',
  'dirs',
  'nodes',
  'rows',
  'files',
  'reachedFrom',
  'affectedEntrypoints',
  'testsToRun',
]);
const MENTION_FIELDS = new Set(['mentionedIn', 'textMentions']);
export function scopePaths<T extends { graph?: { root?: string } } | undefined>(
  data: T,
  queryRoot?: string,
  workspaceRoot = process.cwd()
): T {
  const scopeRoot = data?.graph?.root ?? queryRoot;
  const root =
    scopeRoot &&
    relative(workspaceRoot, resolve(workspaceRoot, scopeRoot))
      .split(sep)
      .join('/');
  // A graph outside the workspace (a clone in an allowed root) is answered relative to its own root already.
  if (!root || root === '.' || root === '..' || root.startsWith('../'))
    return data;
  const underRoot = (text: string) =>
    text === root || text.startsWith(`${root}/`);
  const reference = (item: unknown): unknown => {
    if (typeof item === 'string')
      return underRoot(item) ? posix.relative(root, item) || '.' : item;
    if (Array.isArray(item)) return item.map(reference);
    visit(item);
    return item;
  };
  const mention = (item: unknown): unknown => {
    if (typeof item === 'string') {
      // A mention is `path` or `path:line`; the path may hold any character, a line break included.
      const [, path, line = ''] = /^(.*?)((?::\d+)?)$/s.exec(item)!;
      return posix.relative(root, path) + line;
    }
    if (Array.isArray(item)) return item.map(mention);
    if (item && typeof item === 'object')
      return Object.fromEntries(
        Object.entries(item).map(([k, v]) => [k, mention(v)])
      );
    return item;
  };
  const visit = (value: unknown): void => {
    if (Array.isArray(value)) return value.forEach(visit);
    if (!isRecord(value)) return;
    for (const [key, item] of Object.entries(value)) {
      if (key === 'path' && typeof item === 'string')
        value[key] = posix.relative(root, item);
      else if (key === 'next' || key === 'related' || key === 'graph') continue;
      else if (REFERENCE_FIELDS.has(key)) value[key] = reference(item);
      else if (MENTION_FIELDS.has(key)) value[key] = mention(item);
      else visit(item);
    }
  };
  visit(data);
  return data;
}

// The array a `next.<name>` continuation extends: a cycle row's members, or a summary/baseline evidence list.
function listOf(
  name: string,
  first: GraphPage,
  rows: unknown[],
  pageStart: number
): unknown[] {
  const cycle = /^cycle(\d+)$/.exec(name);
  if (cycle) {
    const member = rows[pageStart + Number(cycle[1])];
    if (!isRecord(member) || !Array.isArray(member.nodes))
      throw new Error(`Cycle member continuation ${name} has no cycle row`);
    delete member.nodesTruncated;
    return member.nodes;
  }
  // An impact page gives the count; the branch carries the actual entries.
  const summary = first.summary;
  if (summary && Number.isInteger(summary[name])) {
    const entries: unknown[] = [];
    summary[name] = entries;
    return entries;
  }
  const [section, field, extra] = name.split('.');
  const holder = first[section];
  const list = isRecord(holder) ? holder[field] : undefined;
  if (
    !['summary', 'baseline'].includes(section) ||
    extra ||
    !Array.isArray(list)
  )
    throw new Error(`Unknown graph evidence list: ${name}`);
  return list;
}

export interface ReadGraphOptions {
  run?: GraphRun;
  signal?: AbortSignal;
  /** Each raw page before it is joined, with its first row's data restated as snapshot keys. */
  save?: (input: unknown, raw: ToolReply, data: GraphPage | undefined) => void;
  onPage?: (data: GraphPage, index: number) => void;
  snapshotRoot?: string | (string | undefined)[];
  workspaceRoot?: string;
  collectionPaths?: string[];
  collectionRefs?: CollectionSchema['collectionRefs'];
  /** Caller guarantees `run` returns fresh objects not retained elsewhere; ignored when `save` is set. */
  ownedRows?: boolean;
  /** The page size of the fresh call (default RESPONSE_CHARS); its continuations keep it. */
  responseChars?: number;
  /**
   * Each answer as the tool states it (`graphQuery --all-pages`): paths stay as served, an error row or an answer
   * without a rows list (stats, node) comes back whole, and the arrays a later page of the row states beside its
   * rows (warnings, partialReasons, hints) join the first page's without repeats.
   */
  verbatim?: boolean;
}

// A failed row: its error fields, which the contract states instead of rows.
const failed = (data: Pick<GraphPage, 'error' | 'errorCode'> | undefined) =>
  Boolean(data?.errorCode || data?.error);

// The arrays a later page of a row states beside its rows, added to the first page's without repeats.
function joinContext(first: GraphPage, later: GraphPage) {
  for (const [key, value] of Object.entries(later)) {
    if (key === 'rows' || !Array.isArray(value)) continue;
    const kept = first[key];
    if (!Array.isArray(kept)) {
      first[key] ??= value;
      continue;
    }
    for (const item of value)
      if (!kept.some(seen => isDeepStrictEqual(seen, item))) kept.push(item);
  }
  if (later.isPartial) first.isPartial = true;
}

// Every row of one graphQuery row, read to its end: the reply's `next` pages (one read follows them all, each
// page a slice), every `summary.*`/`baseline.*` evidence
// list (`next['summary.x']`) and every cycle's member list (`next.cycle<i>`, i = the row on its page). Raw pages
// reach save() before they are joined, with each page's data, its paths restated as snapshot keys ([`scopePaths`]),
// which the result keeps too. Pages carry no row offset (it lives in the cursor), so exactly-once is
// checked by count: a list's rows, the ones already shown included, must end equal to its `total`. A repeated
// input, a count mismatch or a missing continuation rejects: the result is complete or there is none. The result
// is the first page's data with `rows` holding every row and no `pagination` or `next`.
export async function readGraph(
  row: GraphQueryQuery,
  options?: ReadGraphOptions
) {
  const [answer] = await readGraphs([row], options);
  return answer;
}

export async function readGraphs(
  queries: readonly GraphQueryQuery[],
  {
    run = graphCall,
    ownedRows,
    signal,
    save,
    onPage = () => {},
    snapshotRoot,
    workspaceRoot,
    collectionPaths,
    collectionRefs,
    responseChars = RESPONSE_CHARS,
    verbatim = false,
  }: ReadGraphOptions = {}
) {
  const seen = new Set<string>();
  // Internal exports and freshness checks pin a published id. A verbatim CLI
  // request may instead name a native alias, resolved by its first answer.
  const snapshots = new Map<number, string>();
  if (!verbatim)
    queries.forEach(({ graph }, index) => {
      if (graph) snapshots.set(index, graph);
    });
  const scoped = (data: GraphPage, index: number) =>
    verbatim
      ? data
      : scopePaths(
          data,
          (Array.isArray(snapshotRoot) ? snapshotRoot[index] : snapshotRoot) ??
            queries[index].path,
          workspaceRoot
        );
  async function read(input: unknown, branch?: number) {
    signal?.throwIfAborted();
    const key = JSON.stringify(input);
    if (seen.has(key))
      throw new Error('Repeated graph continuation; evidence is incomplete');
    seen.add(key);
    const indexOf = (result: ToolResult) => {
      const index =
        branch ?? result.index ?? (queries.length === 1 ? 0 : undefined);
      if (index === undefined || !queries[index])
        throw new Error(`Unexpected graph query result index ${index}`);
      return index;
    };
    const response = await readResponse('graphQuery', input, {
      run: signal ? (tool, args) => run(tool, args, { signal }) : run,
      ownedRows: ownedRows ?? run === graphCall,
      collectionPaths,
      collectionRefs,
      onPage:
        save &&
        ((raw, call) => {
          const first = raw.results?.[0];
          // graphQuery row data; its rows are checked when the pages are joined.
          save(
            call.input,
            raw,
            first?.data &&
              scoped(structuredClone(first.data) as GraphPage, indexOf(first))
          );
        }),
      onResult: result => {
        const index = indexOf(result);
        // A verbatim walk keeps a failed row as its answer (collect returns it whole).
        if (verbatim && failed(result.data)) return;
        // The assembled row is private to this walk. Stream it only after its final fragment.
        const data = scoped(
          dataOf('graphQuery', { results: [result] }) as GraphPage,
          index
        );
        const snapshot = data.graph?.id;
        if (snapshot !== undefined) {
          if (snapshots.has(index) && snapshots.get(index) !== snapshot)
            throw new Error('Graph snapshot changed during pagination');
          snapshots.set(index, snapshot);
        }
        if (typeof data.from === 'string' && Array.isArray(data.rows)) {
          // The rows of an answer with a `from` are its edges.
          for (const edge of data.rows as { from?: unknown }[])
            edge.from ??= data.from;
        }
        if (Array.isArray(data.rows)) restoreRows(data);
        onPage(data, index);
      },
    });
    const slices = new Map<number, GraphPage[]>();
    // Return slices in their original row order, even across interleaved query fragments.
    for (const result of response.results) {
      const index = indexOf(result);
      if (!slices.has(index)) slices.set(index, []);
      // graphQuery row data; collect checks each page's rows.
      slices.get(index)!.push(result.data as GraphPage);
    }
    return slices;
  }
  async function extras(
    data: GraphPage,
    first: GraphPage,
    rows: unknown[],
    pageStart: number,
    index: number
  ) {
    for (const [name, call] of Object.entries(data.next ?? {})) {
      if (name === 'retry' || name === 'restart') continue;
      if (call?.tool !== 'graphQuery' || !call.input)
        throw new Error(`Missing graph continuation for ${name}`);
      const count = first.summary?.[name];
      const list = listOf(name, first, rows, pageStart);
      const pages = await read(call.input, index);
      const tail = await collect(pages.get(index), index, list.length);
      // A failed evidence list leaves its answer incomplete, verbatim or not.
      if (failed(tail))
        throw Object.assign(
          new Error(
            `graphQuery ${tail.errorCode ?? 'error'}: ${tail.error ?? 'evidence list failed'} (${name})`
          ),
          { errorClass: tail.errorClass }
        );
      for (const row of tail.rows) list.push(row);
      if (Number.isInteger(count) && list.length !== count)
        throw new Error(`Incomplete graph evidence list: ${name}`);
    }
  }
  // `shown`: rows of this list an earlier page already carried (a summary list or a cycle's first members).
  async function collect(
    slices: GraphPage[] | undefined,
    index: number,
    shown = 0
  ): Promise<GraphAnswer> {
    if (!slices?.length)
      throw new Error(`Missing graph query result at index ${index}`);
    const first = slices[0];
    if (verbatim && failed(first)) return first as GraphAnswer;
    // A verbatim answer without a rows list on any page (stats, node) is its first page, its evidence lists joined.
    const listed = !verbatim || slices.some(data => Array.isArray(data.rows));
    const totals = new Set(
      slices.map(data => data.pagination?.total).filter(isInteger)
    );
    if (totals.size > 1)
      throw new Error('Graph pagination.total changed within an evidence list');
    const [total] = totals;
    const rows: unknown[] = [];
    // A page without `rows` is a contract change, not an empty answer: fail rather than build an empty graph.
    for (const data of slices) {
      if (listed && !Array.isArray(data.rows))
        throw new Error(
          `graphQuery page has no rows array: ${Object.keys(data).join(',')}`
        );
      if (verbatim && data !== first) joinContext(first, data);
      const pageStart = rows.length;
      for (const row of data.rows ?? []) rows.push(row);
      if (Number.isInteger(total) && shown + rows.length > total)
        throw new Error(
          'Graph pages repeat rows: more rows than pagination.total'
        );
      await extras(data, first, rows, pageStart, index);
    }
    if (Number.isInteger(total) && shown + rows.length !== total)
      throw new Error('Graph evidence ends without a required continuation');
    const answer = listed ? Object.assign(first, { rows }) : first;
    delete answer.next;
    delete answer.pagination;
    return answer as GraphAnswer;
  }
  const pages = await read({ queries, responseChars });
  return Promise.all(
    queries.map((_, index) => collect(pages.get(index), index))
  );
}
