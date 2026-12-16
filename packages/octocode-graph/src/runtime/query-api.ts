// The graph query language over one data.json (pure functions; the server, the channel, this CLI and the offline
// viewer's worker share it).
//   evidence <file>                 measured file observations from attached traces, coverage and profiles
//   overview [n|all]               coverage and ranked multi-file communities with their leading files
//   search <text> [--files|--symbols] [--all] [--kind|--lang|--role|--path <v>] [--exported] [--param|--returns <type>]
//          [--provider]   files and symbols: name matches first, then BM25F over their documents
//   context <file|symbol...> [--tokens N] [--from K]   what surrounds them, by personalized PageRank, cut to a budget
//   about <file|symbol>            metrics, community, direct dependencies and dependents (or callers and callees)
//   critical functions|points [n|all], critical path [<file>] [--up]   central functions, cut points, longest chain
//   impact <file> [depth N]        every file that transitively depends on <file>
//   deps | dependents <file> [depth N]   forward / reverse neighbors (default depth 1)
//   path <a> <b>                   the strongest dependency path a → b (Dijkstra, cost 1/weight)
//   cycle <file>                   its strongly connected set, ordered along one ring through it
//   community <file|id>            members by PageRank and links to other communities
//   callers | callees <file#symbol|name>   symbol-level calls with provenance
//   top <metric> [n|all]           files ranked by pagerank, betweenness, inWeight, outWeight, core or depth
//   reach <entry...> [--eager] [--forbid <file|dir|pkg:name>...]   what an entry loads: files, bytes, packages, chains
//   why <entry> <file|pkg:name> [--eager]   the route through every first hop that loads it, each hop's line and kinds
//   hubs [n|all] [<dir>]           files ranked by importers × what each import pulls in; `hubs <file>` its importers
//   bundle [<output>] [--diff]     what a bundler shipped (enrich evidence): outputs, bytes by file and package, vs reach
//   hot [files|functions] [n|all] [--from <file>]   profile cost per file or function, self and total (enrich evidence)
// `--tests` includes test-only edges; `--imports` walks import edges only; `--weak` adds edges backed only by
// medium/low-confidence name-bound calls (walks follow strong edges by default); `--runtime` walks imports that run
// (no type-only imports), `--eager` only those that run while the importer loads (no dynamic import()). `--count`
// answers the count, `--group dir|dir:N|chunk|package|depth` the counts per group. Result: { ok, op, text, error?,
// candidates?, nodes, edges, rows, summary, stats }.
import { links } from './query-links.ts';
import {
  QueryError,
  indexOf,
  resolveFile,
  textOf,
  type QueryData,
} from './query-index.ts';
import * as ops from './query-ops.ts';
import { about, search } from './query-search.ts';
import { context, CONTEXT_TOKENS } from './query-context.ts';
import { critical } from './query-critical.ts';
import { region } from './query-flow.ts';
import { bare, nearest, readQuery } from './query-forgiving.ts';
import { hopsText, reach, why, type Hop } from './query-reach.ts';
import { hubs } from './query-hubs.ts';
import { bundle } from './bundle.ts';
import { evidence } from './query-evidence.ts';
import { hot } from './profile.ts';
import { formatBytes, grouped, isGroupRow } from './query-group.ts';
import type { NextCalls, Op, OpResult, QueryArgs, Row } from './query-ops.ts';
import type { LoadMode } from '../loads.ts';
import { parsePage, PageError } from './paging/index.ts';
import { replayQuery } from './query-replay.ts';

export type { QueryData } from './query-index.ts';
export type { OpResult, Row } from './query-ops.ts';

export const OPS: Record<string, Op> = {
  overview: ops.overview,
  evidence,
  search,
  about,
  context,
  critical,
  region,
  files: ops.fileRecords,
  impact: ops.impact,
  deps: ops.deps,
  dependents: ops.dependents,
  path: ops.path,
  cycle: ops.cycle,
  order: ops.dependencyOrder,
  trace: ops.trace,
  community: ops.community,
  callers: ops.callers,
  callees: ops.callees,
  top: ops.top,
  links,
  reach,
  why,
  hubs,
  bundle,
  hot,
};
export const HINT =
  'overview [n|all] · evidence <file> · search <text> [--files|--symbols] [--all] [--kind|--lang|--role|--path <value>] [--exported] [--param|--returns <type>] [--unsigned] [--provider] · about <file|symbol> · context <file|symbol...> [--tokens N] [--from K] · critical functions|points [n|all] · critical path [<file>] [--up] · region <entry> <outcome> · files <file...> · impact <file...> [depth N] · deps|dependents <file...> [depth N] · path <a> <b> [--hops] [--avoid <file|dir>...] · cycle [<file>] · order <file> · trace <file|file#symbol> <pattern> · community <file|id> · callers|callees <file#symbol|name> · top <metric> [n|all] · links [<file>] [--unresolved|--stale] [--rule md-link|md-path|md-cite|md-symbol|manifest|tsconfig|contract|md-contract|agent] · reach <entry...> [--eager] [--forbid <file|dir|pkg:name>...] · why <entry> <file|pkg:name> [--eager] · hubs [n|all] [<dir>] · hubs <file> · path <a> <b> --all [n] · bundle [<output>] [--diff] · hot [files|functions|paths] [n|all] [--from <file>] [--cpu|--heap] [--workload NAME] · --runtime · --eager · --count · --group dir|dir:N|chunk|package|depth · --tests · --imports · --weak';

const SPACE = /\s/;

// Words, with "double" or 'single' quotes keeping spaces. Inside double quotes `\"` and `\\` read as `"` and `\`,
// except that a backslash reads alone when only that lets a quote close the word (`"a\"` is `a\`). A quote that
// nothing closes is part of a plain word. Linear in the text.
export function tokenize(text: unknown): string[] {
  const s = textOf(text);
  // closes[i]: the quote that ends a double-quoted word whose text starts at i, or -1. An escape is read first; its
  // backslash reads alone only when the text after the escape has no quote to close on.
  const closes = new Int32Array(s.length + 1).fill(-1);
  for (let i = s.length - 1; i >= 0; i--) {
    const escape =
      s[i] === '\\' && (s[i + 1] === '"' || s[i + 1] === '\\')
        ? closes[i + 2]
        : -1;
    closes[i] = s[i] === '"' ? i : escape >= 0 ? escape : closes[i + 1];
  }
  const words: string[] = [];
  for (let i = 0; i < s.length;) {
    if (SPACE.test(s[i])) {
      i++;
      continue;
    }
    const end =
      s[i] === '"' ? closes[i + 1] : s[i] === "'" ? s.indexOf("'", i + 1) : -1;
    if (end >= 0) {
      const body = s.slice(i + 1, end);
      words.push(s[i] === '"' ? body.replace(/\\(["\\])/g, '$1') : body);
      i = end + 1;
      continue;
    }
    let j = i + 1;
    while (j < s.length && !SPACE.test(s[j])) j++;
    words.push(s.slice(i, j));
    i = j;
  }
  return words;
}

const DEPTH = /^(?:--)?depth(?:=(.+))?$/i;
function depthValue(v: string | undefined, allowZero: boolean) {
  if (/^(all|\*|inf)$/i.test(String(v))) return Infinity;
  const n = Number(v);
  if (
    v === undefined ||
    !/^\d+$/.test(v) ||
    !Number.isSafeInteger(n) ||
    n < (allowZero ? 0 : 1)
  )
    throw new QueryError(
      `depth must be a ${allowZero ? 'nonnegative' : 'positive'} integer or all, not ${v ?? 'nothing'}`
    );
  return n;
}

// Ops whose walk takes a depth; elsewhere `depth` is an ordinary word (top depth, find depth).
const WALKS = new Set(['impact', 'deps', 'dependents', 'reach']);
const GROUPS = /^(dir(:[1-9]\d*)?|chunk|package|depth)$/;

// Arguments, `--tests`, `--imports`, `--weak`, `--runtime`, `--eager`, `--count`, `--group <key>`, and (for walks)
// `depth N` / `--depth N` / `depth=N` anywhere after the op.
export function parseArgs(
  tokens: string[],
  { walk = true, path = false, trace = false } = {}
): QueryArgs {
  const args: string[] = [];
  let hops = false,
    count = false;
  let group: string | undefined;
  let tests = false,
    imports = false,
    weak = false,
    load: LoadMode | null = null,
    depth: number | null = null;
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i];
    const m = walk || (trace && t.startsWith('--')) ? DEPTH.exec(t) : null;
    if (t === '--hops' && path) hops = true;
    else if (t === '--tests') tests = true;
    else if (t === '--imports') imports = true;
    else if (t === '--weak') weak = true;
    else if (t === '--runtime') load ??= 'runtime';
    else if (t === '--eager') load = 'eager';
    else if (t === '--count') count = true;
    else if (t === '--group' || t.startsWith('--group=')) {
      const key = t.includes('=') ? t.slice(t.indexOf('=') + 1) : tokens[++i];
      if (!GROUPS.test(key ?? ''))
        throw new QueryError(
          `--group takes dir, dir:N, chunk, package or depth, not ${key ?? 'nothing'}`
        );
      group = key;
    } else if (m) depth = depthValue(m[1] ?? tokens[++i], trace);
    else args.push(t);
  }
  return {
    args,
    tests,
    imports,
    weak,
    load,
    depth,
    ...(hops && { hops }),
    ...(count && { count }),
    ...(group && { group }),
  };
}

export interface Candidate {
  id: string;
  query: string;
}

// Each candidate as the same query with the ambiguous argument replaced, so a viewer or agent can re-run it.
function candidateRows(tokens: string[], error: QueryError): Candidate[] {
  const quote = (t: string) =>
    /[\s"']/.test(t) ? `"${t.replace(/["\\]/g, '\\$&')}"` : t;
  return error.candidates.map(id => ({
    id,
    query: tokens
      .map(t => quote(t === error.arg ? id + (error.anchor ?? '') : t))
      .join(' '),
  }));
}

/** What the answer covers: the export root, its snapshot and the coverage it recorded. */
export interface QueryScope {
  scopes?: string[];
  root: string | null;
  snapshot: string | null;
  isPartial: boolean | null;
  partialReasons: string[];
  revision?: string;
  baseSha256?: string;
}

/** One answer: `ok` with the op's rows, or `ok: false` with the error and re-runnable candidates. */
export interface QueryResult extends OpResult {
  ok: boolean;
  /** How a loosely typed query was read: the exact query that answered and each change made. */
  readAs?: { query: string; notes: string[] };
  op: string;
  text: string;
  scope: QueryScope;
  error?: string;
  candidates?: Candidate[];
  lspStatus?: 'pending';
  tests?: true;
  imports?: true;
  weak?: true;
  load?: LoadMode;
  /** A rule the query states was broken (reach --forbid): the CLI exits 1. */
  failed?: true;
}

const empty = (): Pick<OpResult, 'nodes' | 'edges' | 'rows'> => ({
  nodes: [],
  edges: [],
  rows: [],
});

/** Runs one query text over data `D`; never throws for a bad query (ok:false with error and candidates). */
export function runQuery(D: QueryData, text: unknown): QueryResult {
  const q = textOf(text).trim();
  const coverage = D.coverage ?? D.snapshot;
  const scope: QueryScope = {
    ...(D.coverage?.scopes && { scopes: D.coverage.scopes }),
    root: D.section ?? null,
    snapshot: D.snapshot?.id ?? null,
    isPartial: coverage?.isPartial ?? null,
    partialReasons: coverage?.partialReasons ?? [],
    ...(D.enrichment && {
      revision: D.enrichment.revision,
      baseSha256: D.enrichment.baseSha256,
    }),
  };
  let page;
  try {
    page = parsePage(tokenize(q));
  } catch (error) {
    if (!(error instanceof PageError)) throw error;
    return {
      ok: false,
      op: tokenize(q)[0] ?? '',
      text: q,
      scope,
      ...empty(),
      error: error.message,
      summary: error.message,
    };
  }
  const reading = readQuery(page.tokens, Object.keys(OPS));
  const tokens = reading.tokens;
  const op = (tokens[0] ?? '').toLowerCase();
  if (op === 'context' && !page.request.explicit)
    page.request.tokens = CONTEXT_TOKENS;
  const base = {
    op,
    text: q,
    scope,
    ...(D.callStats?.lsp === 'pending' && { lspStatus: 'pending' as const }),
  };
  if (op === 'help' || op === '?') {
    return {
      ok: true,
      ...base,
      ...empty(),
      summary: `Forms: ${HINT}`,
    };
  }
  if (reading.candidates) {
    const error = `${reading.reason ?? `unknown query "${tokenize(q)[0]}": several queries are that close`}; re-run one`;
    return {
      ok: false,
      ...base,
      error,
      candidates: reading.candidates.map(query => ({
        id: query.split(' ')[0],
        query,
      })),
      ...empty(),
      summary: error,
    };
  }
  // The op's own function: a name only `Object.prototype` has (`constructor`, `toString`) is an unknown query.
  const run = Object.hasOwn(OPS, op) ? OPS[op] : undefined;
  if (typeof run !== 'function') {
    const files = tokens.filter(t => /[/.]/.test(t) && !t.startsWith('-'));
    // A file where the op belongs (`src/a.ts src/b.ts`): the queries that ask about it, not the whole grammar.
    if (files.length && files[0] === tokens[0]) {
      const [a, b] = files;
      const asks = [
        ...(b ? [`path ${a} ${b}`] : []),
        ...['about', 'deps', 'dependents', 'reach'].map(o => `${o} ${a}`),
      ];
      const error = `"${tokens.join(' ')}" starts with a file, not a query; ask one of: ${asks.join(' · ')}`;
      return {
        ok: false,
        ...base,
        error,
        candidates: asks.map(query => ({ id: query.split(' ')[0], query })),
        ...empty(),
        summary: error,
      };
    }
    const error = op
      ? `unknown query "${op}"; try: ${HINT}`
      : `empty query; try: ${HINT}`;
    return { ok: false, ...base, error, ...empty(), summary: error };
  }
  const answer = (
    operation: Op,
    words: string[],
    notes: string[]
  ): QueryResult => {
    const p = parseArgs(words.slice(1), {
      walk: WALKS.has(op),
      path: op === 'path',
      trace: op === 'trace',
    });
    // Search ranking selects every match; delivery paging, rather than a top-20 cutoff, owns the window.
    if (op === 'search' && !p.args.includes('--all')) p.args.push('--all');
    if (op === 'context') {
      p.complete = true;
      p.args.push('--tokens', String(page.request.tokens));
    }
    return replayQuery(D, words, page.request, () => {
      const I = indexOf(D, {
        tests: p.tests,
        imports: p.imports,
        weak: p.weak,
        load: p.load,
      });
      const r = grouped(I, operation(I, p), p);
      const full: QueryResult = {
        ok: true,
        ...base,
        ...(notes.length && { readAs: { query: words.join(' '), notes } }),
        ...empty(),
        ...r,
        ...(p.tests ? { tests: true as const } : {}),
        ...(p.imports ? { imports: true as const } : {}),
        ...(p.weak ? { weak: true as const } : {}),
        ...(p.load ? { load: p.load } : {}),
      };
      return full;
    });
  };
  // A name is looked up as written first. One that is unknown and in no id is read without the punctuation around it
  // (`runQuery?`, `(a.ts)`, each such name in turn); one still unknown may be misspelled: one near name is read in its
  // place, several are offered.
  const attempt = (words: string[], notes: string[]): QueryResult => {
    try {
      return answer(run, words, notes);
    } catch (error) {
      if (error instanceof PageError)
        return {
          ok: false,
          ...base,
          ...empty(),
          error: error.message,
          summary: error.message,
        };
      if (!(error instanceof QueryError)) throw error;
      const unknown = !error.candidates.length && error.arg ? error.arg : null;
      const plain = unknown === null ? null : bare(unknown);
      // Each retry drops one name's punctuation for good (bare is idempotent), so the retries end.
      if (
        unknown !== null &&
        plain !== null &&
        plain !== unknown &&
        words.includes(unknown)
      )
        return attempt(
          words.map(t => (t === unknown ? plain : t)),
          [...notes, `dropped punctuation from "${unknown}"`]
        );
      const near =
        op !== 'evidence' && unknown !== null ? nearNames(D, unknown) : [];
      if (near.length === 1 && unknown !== null) {
        try {
          return answer(
            run,
            words.map(t => (t === unknown ? near[0] : t)),
            [...notes, `no name is "${unknown}": read as ${near[0]}`]
          );
        } catch (retry) {
          if (!(retry instanceof QueryError)) throw retry;
        }
      }
      const candidates = error.candidates.length
        ? candidateRows(words, error)
        : near.map(id => ({
            id,
            query: words.map(t => (t === unknown ? id : t)).join(' '),
          }));
      const message =
        near.length > 1
          ? `${error.message}; these names are close`
          : error.message;
      return {
        ok: false,
        ...base,
        error: message,
        ...(candidates.length ? { candidates } : {}),
        ...empty(),
        summary: message,
      };
    }
  };
  return attempt(tokens, reading.notes);
}

// Files (by path or file name) and symbols (by name) nearest a misspelled argument, as ids a query accepts.
function nearNames(D: QueryData, arg: string) {
  const I = indexOf(D);
  const looksLikeFile = /[/.]/.test(arg.replace(/#.*$/, ''));
  const pool = new Map<string, string[]>();
  const add = (name: string, id: string) => {
    const list = pool.get(name) ?? [];
    list.push(id);
    pool.set(name, list);
  };
  if (looksLikeFile)
    for (const id of I.ids) {
      add(id, id);
      add(id.slice(id.lastIndexOf('/') + 1), id);
    }
  else
    for (const s of I.symbols().byId.values())
      add(s.name.split('.').pop() ?? s.name, s.id);
  const { best } = nearest(
    looksLikeFile ? arg.replace(/^\.\//, '') : arg,
    pool.keys()
  );
  return [...new Set(best.flatMap(name => pool.get(name) ?? []))].sort();
}

export interface NodeProblem {
  arg: string;
  error: string;
  candidates: string[];
}

/** Node arguments (paths, suffixes, ids, file#symbol) → ids; anything unknown or ambiguous is listed, not guessed. */
export function resolveNodes(
  D: QueryData,
  list: readonly unknown[] | undefined
) {
  const I = indexOf(D);
  const ids: string[] = [];
  const problems: NodeProblem[] = [];
  for (const arg of list ?? []) {
    try {
      ids.push(resolveFile(I, arg));
    } catch (error) {
      if (!(error instanceof QueryError)) throw error;
      problems.push({
        arg: textOf(arg),
        error: error.message,
        candidates: error.candidates,
      });
    }
  }
  return { ids: [...new Set(ids)], problems };
}

function rowLine(r: Row) {
  if (isGroupRow(r))
    return `${r.id}  ${r.count} ${r.count === 1 ? 'row' : 'rows'}${r.bytes != null ? `  ${formatBytes(Number(r.bytes))}` : ''}`;
  const symbol = r.symbol
    ? `${r.name ?? r.symbol} (${r.via ?? r.kind ?? 'symbol'}${r.confidence ? `/${r.confidence}` : ''}${(r.count ?? 1) > 1 ? ` ×${r.count}` : ''})`
    : null;
  const tags = [
    r.role ?? null,
    r.relation && typeof r.query === 'string' ? `→ ${r.query}` : null,
    r.component != null ? `group ${r.component + 1}` : null,
    r.depth != null ? `d${r.depth}` : null,
    r.rank != null ? `#${r.rank}` : null,
    r.order != null ? `ring ${r.order}` : null,
    typeof r.cycleId === 'number' ? `cycle ${r.cycleId}` : null,
    r.weight != null ? `w ${r.weight}` : null,
    r.value != null && !r.parts && typeof r.importers !== 'number'
      ? `${r.value}`
      : null,
    r.pagerank != null && r.match == null ? `pr ${r.pagerank}` : null,
    r.endpoint ?? null,
    symbol,
    r.match != null ? `${r.symbol ? '' : 'file  '}${r.match}` : null,
    r.callSites
      ? `${r.callSites} call site${r.callSites === 1 ? '' : 's'}`
      : null,
    r.callers != null
      ? `${r.callers} caller${r.callers === 1 ? '' : 's'} in ${r.callerFiles ?? '?'} file${r.callerFiles === 1 ? '' : 's'}, ${r.transitiveCallers ?? '?'} transitive`
      : null,
    r.parts ? `cuts off ${r.value}, parts ${r.parts.join('/')}` : null,
    r.nextCall
      ? `→ ${r.nextCall.target}  ${r.nextCall.via} ${r.nextCall.confidence}${r.nextCall.lines.length ? ` at ${r.nextCall.lines.join(',')}` : ''}`
      : null,
    r.fromEntry != null
      ? `${r.mustPass ? 'must pass  ' : ''}+${r.fromEntry}/−${r.toOutcome}`
      : null,
    typeof r.load === 'string' ? r.load : null,
    r.bytes !== undefined ? formatBytes(r.bytes as number | null) : null,
    typeof r.cost === 'string' ? r.cost : null,
    typeof r.importers === 'number'
      ? `${r.importers} importer${r.importers === 1 ? '' : 's'} × ${r.closureBytes != null ? `${formatBytes(Number(r.closureBytes))} (${String(r.closureFiles)} files) = ${formatBytes(Number(r.value))} modeled across importers` : `${String(r.closureFiles)} files (sizes missing)`}`
      : null,
    typeof r.verdict === 'string' ? r.verdict : null,
    Array.isArray(r.names) && r.names.length
      ? `takes ${r.names.join(', ')}`
      : null,
    Array.isArray(r.direct)
      ? `import directly from ${r.direct.join(', ')}`
      : null,
    typeof r.route === 'number' && Array.isArray(r.chain)
      ? `route ${r.route}: ${hopsText(r.chain as Hop[])}`
      : null,
    typeof r.route === 'number' && Array.isArray(r.path) && !r.chain
      ? `route ${r.route}: ${(r.path as string[])
          .map((id, k) => {
            const load = k
              ? (r.hopLoads as (string | null)[] | undefined)?.[k - 1]
              : null;
            return k
              ? `${load && load !== 'eager' && load !== 'compile' ? ` →[${load}] ` : ' → '}${id}`
              : id;
          })
          .join('')}`
      : null,
    Array.isArray(r.kinds) && r.kinds.length ? `[${r.kinds.join(', ')}]` : null,
    r.through ? `via ${r.through}` : null,
    r.nextFile ? `→ ${r.nextFile}` : null,
    Array.isArray(r.members)
      ? `${r.members.length} files: ${r.members.join(' ')}`
      : null,
  ].filter(Boolean);
  const location = r.loc
    ? r.loc.path + (r.loc.line == null ? '' : `:${r.loc.line}`)
    : '';
  return `${location}${tags.length ? `  ${tags.join('  ')}` : ''}`;
}

/**
 * A page's rows as printed: without a field every row restates, which the legend line names once with the rule
 * that rebuilds it. Each rule holds for the whole page or is not used: a row with a `symbol` states its `id` unless
 * every such row's `symbol` is `id#…` (no `id` holding a `#`); a row with an `id` states its `label` unless every
 * such row's is the last segment of `id`; a `loc` states its `path` unless every `loc` on the page is at `id`; a
 * row with a `symbol` states its `name` unless every such row's `symbol` is `id#name` or `id#Parent.name` (an
 * overload's with `@<n>` after it); a row states its `rank` unless every row's is its number in the answer; and
 * `chunk` unless every row shares it.
 */
function leanRows(rows: unknown[], from: number) {
  type Fields = Record<string, unknown>;
  const isRow = (row: unknown): row is Fields =>
    !!row && typeof row === 'object' && !Array.isArray(row);
  const objects = rows.filter(isRow);
  const text = (value: unknown) => (typeof value === 'string' ? value : null);
  const plainId = (row: Fields) => {
    const id = text(row.id);
    return id !== null && !id.includes('#') ? id : null;
  };
  const bySymbol = objects.filter(row => text(row.symbol) !== null);
  const located = objects.filter(row => isRow(row.loc));
  const rules = {
    id: bySymbol.every(row => {
      const id = plainId(row);
      return id !== null && text(row.symbol)!.startsWith(`${id}#`);
    }),
    label: objects
      .filter(row => text(row.id) !== null)
      .every(row => row.label === text(row.id)!.split('/').pop()),
    locPath: located.every(
      row => text(row.id) !== null && (row.loc as Fields).path === row.id
    ),
    name: bySymbol.every(row => {
      const id = plainId(row);
      const symbol = text(row.symbol)!;
      return (
        id !== null &&
        typeof row.name === 'string' &&
        symbol.startsWith(`${id}#`) &&
        symbol
          .slice(id.length + 1)
          .replace(/@\d+$/, '')
          .split('.')
          .pop() === row.name
      );
    }),
    rank: rows.every((row, at) => isRow(row) && row.rank === from + at + 1),
  };
  const chunks = new Set(objects.map(row => row.chunk));
  const chunk =
    objects.length > 1 &&
    objects.length === rows.length &&
    chunks.size === 1 &&
    typeof objects[0].chunk === 'string'
      ? objects[0].chunk
      : null;
  const left = new Set<string>();
  const drop = (row: Fields, field: string, rule: string) => {
    if (field in row) {
      delete row[field];
      left.add(rule);
    }
  };
  const printed = rows.map(entry => {
    if (!isRow(entry)) return entry;
    const row = { ...entry };
    if (rules.id && text(row.symbol) !== null)
      drop(row, 'id', 'id (symbol before #)');
    // A row without an `id` keeps its `label`: nothing rebuilds it.
    if (rules.label && text(entry.id) !== null)
      drop(row, 'label', 'label (the last segment of id)');
    if (rules.locPath && isRow(row.loc)) {
      const loc = { ...row.loc };
      drop(loc, 'path', 'loc.path (id)');
      row.loc = loc;
    }
    if (rules.name && text(row.symbol) !== null)
      drop(
        row,
        'name',
        'name (the last . segment of symbol after id#, before an overload @n)'
      );
    if (rules.rank) drop(row, 'rank', 'rank (the row number)');
    if (chunk !== null) delete row.chunk;
    return row;
  });
  // The rule that rebuilds `id` comes first: the others read it.
  const named = [...left].sort(
    (a, b) => Number(b.startsWith('id ')) - Number(a.startsWith('id '))
  );
  const legend = [
    ...(named.length ? [`omit ${named.join(', ')}`] : []),
    ...(chunk !== null ? [`chunk ${JSON.stringify(chunk)} on every row`] : []),
  ].join('; ');
  return { printed, legend: legend ? `rows ${legend}` : null };
}

/** Plain text of a result: the summary, every row with its location, links or candidates. */
export function formatResult(r: QueryResult) {
  const lines = [`${r.ok ? '' : 'error: '}${r.summary ?? r.error ?? ''}`];
  if (typeof r.count === 'number' && !r.rows.length)
    lines.push(`count: ${r.count}`);
  if (r.readAs)
    lines.unshift(`read as: ${r.readAs.query}  (${r.readAs.notes.join('; ')})`);
  if (r.scope?.isPartial)
    lines.push(
      `Partial graph coverage. ${r.scope.partialReasons.join(', ')}${r.scope.scopes ? ` in ${r.scope.scopes.join(', ')}` : ''}`.trim()
    );
  if (r.lspStatus === 'pending') lines.push('LSP confirmation pending.');
  // An unverified status with nothing changed on disk stays in `freshness` (JSON): a constant line says nothing.
  // What disk shows changed (staleFiles, changedDirs) is a warning with the refresh route.
  const freshness = r.freshness as { status?: string } | undefined;
  if (freshness?.status === 'stale')
    lines.push(
      'Source files changed or are missing; this answer uses the saved graph.'
    );
  for (const w of asList<string>(r.warnings)) lines.push(`warning: ${w}`);
  const next = r.next as NextCalls | undefined;
  if (next?.read)
    lines.push(
      `read: octocode-mcp localFetch '${JSON.stringify(next.read.input)}'`
    );
  if (next?.countercheck)
    lines.push(`Check for a bypass: ${next.countercheck}`);
  if (next?.confirm)
    lines.push(
      'Confirm against current source. References may be registrations. Check the binding before counting a call.',
      `confirm: octocode-mcp lspSearch '${JSON.stringify(next.confirm.input)}'`
    );
  if (next?.importers)
    lines.push(`importers (file leads only): ${next.importers}`);
  if (next?.query) lines.push(`more: ${next.query}`);
  if (r.pagination) {
    // A delivery page can contain only nodes, edges or operation-specific metadata. Print each evidence value
    // exactly, including witnesses nested in a row, rather than relying on a row-only presentation.
    const described = new Set([
      'ok',
      'op',
      'text',
      'scope',
      'summary',
      'readAs',
      'lspStatus',
      'tests',
      'imports',
      'weak',
      'load',
      'failed',
      'next',
      'pagination',
      'freshness',
      'warnings',
    ]);
    const page = r.pagination as {
      from: number;
      shown: number;
      total: number;
      oversized?: boolean;
    };
    for (const [field, value] of Object.entries(r)) {
      if (described.has(field) || value === undefined) continue;
      if (Array.isArray(value)) {
        const { printed, legend } =
          field === 'rows'
            ? leanRows(value, page.from)
            : { printed: value, legend: null };
        if (legend) lines.push(`  ${legend}`);
        for (const entry of printed)
          lines.push(`  ${field}: ${JSON.stringify(entry)}`);
      } else lines.push(`  ${field}: ${JSON.stringify(value)}`);
    }
    lines.push(
      `evidence: ${page.from + (page.shown ? 1 : 0)}–${page.from + page.shown} of ${page.total}${page.oversized ? '; indivisible value or routing metadata exceeds the token budget' : ''}`
    );
    return lines.join('\n');
  }
  for (const x of r.rows ?? []) lines.push(`  ${rowLine(x)}`);
  const steps = asList<Record<string, unknown>>(r.steps);
  if (steps.length) {
    const stepPaths = steps.flatMap(step =>
      ['source', 'target', 'path']
        .map(k => (typeof step[k] === 'string' ? step[k].split('#')[0] : ''))
        .filter(p => p.includes('/'))
    );
    const sharedPrefix = commonDirPrefix(stepPaths);
    if (sharedPrefix && steps.length >= 2) {
      lines.push(`  witness pathPrefix: ${sharedPrefix}`);
      const trimPrefix = (v: unknown) =>
        typeof v === 'string' && v.startsWith(sharedPrefix)
          ? v.slice(sharedPrefix.length)
          : v;
      for (const step of steps) {
        lines.push(
          `  ${JSON.stringify({
            ...step,
            ...(step.source !== undefined && {
              source: trimPrefix(step.source),
            }),
            ...(step.target !== undefined && {
              target: trimPrefix(step.target),
            }),
            ...(step.path !== undefined && { path: trimPrefix(step.path) }),
          })}`
        );
      }
    } else {
      for (const step of steps) lines.push(`  ${JSON.stringify(step)}`);
    }
  }
  for (const c of asList<{ source: string; target: string; evidence: unknown }>(
    r.crossings
  ))
    lines.push(`  ${c.source} → ${c.target}  ${JSON.stringify(c.evidence)}`);
  for (const l of asList<{
    community: number;
    label: string | null;
    weight: number;
    out: number;
    in: number;
  }>(r.links))
    lines.push(
      `  link community ${l.community}${l.label ? ` (${l.label})` : ''}: weight ${l.weight} (out ${l.out}, in ${l.in})`
    );
  for (const v of asList<{
    forbidden: string;
    target: string;
    load: string;
    chain: Hop[];
  }>(r.violations))
    lines.push(
      `  VIOLATION ${v.forbidden}: ${v.target} (${v.load}) via ${hopsText(v.chain)}`
    );
  for (const p of asList<{
    id: string;
    kind: string;
    load: string;
    files?: number;
    bytes: number | null;
    bytesIfWhole?: number | null;
    bytesMethod?: string | null;
    importers?: string[];
    chain: string[];
  }>(r.packages))
    lines.push(
      `  package ${p.id}  ${p.kind}  ${p.load}${p.files != null ? `  ${p.files} files` : ''}  ${p.kind === 'workspace' ? `up to ${formatBytes(p.bytesIfWhole)}` : `${formatBytes(p.bytes)}${p.bytesMethod ? ` (${p.bytesMethod})` : ''}`}${p.importers ? `  ${p.importers.length} importer${p.importers.length === 1 ? '' : 's'}` : ''}  chain ${p.chain.join(' → ')}`
    );
  for (const b of asList<{ source: string; target: string; line?: number }>(
    r.boundaries
  ))
    lines.push(
      `  lazy boundary ${b.source}${b.line ? `:${b.line}` : ''} → ${b.target}`
    );
  for (const u of asList<{ source: string; target: string; kinds: string[] }>(
    r.unsettled
  ))
    lines.push(
      `  unsettled ${u.source} → ${u.target} [${u.kinds.join(', ') || 'no kind recorded'}]`
    );
  if (r.candidates?.length)
    lines.push(
      'candidates (re-run one):',
      ...r.candidates.map(c => `  ${c.query}`)
    );
  return lines.join('\n');
}

// Op-specific lists a result may carry (steps, crossings, links), typed by the op that wrote them.
function asList<T = unknown>(value: unknown): T[] {
  return Array.isArray(value) ? (value as T[]) : [];
}

function commonDirPrefix(paths: string[]): string {
  if (paths.length < 2) return '';
  const dirs = paths.map(p => {
    const idx = p.lastIndexOf('/');
    return idx > 0 ? p.slice(0, idx + 1) : '';
  });
  if (dirs.some(d => !d)) return '';
  let prefix = dirs[0];
  for (let i = 1; i < dirs.length && prefix; i++) {
    while (prefix && !dirs[i].startsWith(prefix)) {
      const prev = prefix.lastIndexOf('/', prefix.length - 2);
      prefix = prev >= 0 ? prefix.slice(0, prev + 1) : '';
    }
  }
  return prefix;
}
