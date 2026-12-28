// Compare the stitched graph with call hierarchy from the selected declarations: each one's callees. The selection is
// the functions in hub files, the sources of calls bound between chunks, and every function holding a receiver call
// no syntax rule bound that names a method the repository declares (`client.open(..)` whose receiver type the graph
// does not know): the language server resolves that receiver inside the function. Asking a function for its callees
// resolves one body; asking a method for its callers searches the workspace for its name (measured on the native
// workspace: 4,961 callers probes took 8,076 s of call time, 6,331 callees probes 1,067 s).
// Each batch streams confirmed, new and unanswered relationships.
import { existsSync } from 'node:fs';
import { isCallableKind } from '../graph-model.ts';
import { extname, relative, resolve, join } from 'node:path';
import {
  errorMessage,
  isInteger,
  isRecord,
  octocode,
  pool,
  nativeWorkspaceRoot,
} from './lib.ts';
import { continuations, pagedTool, readResponse } from './tools.ts';
import type { ToolData, ToolResult } from './tools.ts';
import type { ProbeCache, RawCallee } from './graph-cache.ts';
import type {
  CallEdge,
  CallStats,
  Declaration,
  Emit,
  FileNode,
  GraphData,
  LspMode,
  RunEvent,
  SymbolNode,
  StoppedLanguage,
  UnansweredProbe,
} from './types.ts';

/** One definition an lspSearch row names, with the call sites it groups. */
interface LspMatch {
  path?: string;
  symbolName?: string;
  kind?: string;
  line?: number;
  endLine?: number;
  sites?: { line?: number }[];
}

/** A definition with a name and a line: the only ones a callee answer can place. */
type NamedMatch = LspMatch & { symbolName: string; line: number };
const isNamedAt = (m: LspMatch): m is NamedMatch =>
  Boolean(m.symbolName) && isInteger(m.line);

/** The fields read of an lspSearch row's data: its partial state and the definitions it groups by file. */
export type LspData = ToolData & {
  category?: string;
  reason?: string;
  lsp?: {
    level?: string;
    fellBackFrom?: { level?: string; reason?: string };
  };
  resolvedSymbol?: {
    lineDeviation?: unknown;
    foundAtLine?: unknown;
    alternatives?: { foundAtLine?: unknown }[];
  };
  files?: { path: string; matches?: (string | LspMatch)[] }[];
};

// lspSearch emits a span string when the native call row round-trips, and an
// object otherwise. Read only the declaration identity and call sites used by
// the graph. The file grouping names the caller, the path tag the callee.
export function lspMatch(row: string | LspMatch): LspMatch | null {
  if (typeof row !== 'string') return row;
  // Definition and reference hits carry a line gutter, not a call span.
  const hit = /^(\d+):/.exec(row);
  if (hit) return { line: Number(hit[1]) };
  const span = /^(\d+)-(\d+):(\S+) (.+?) \((?=path |at |more )(.+)\)$/.exec(
    row
  );
  if (!span) return null;
  const [, start, end, kind, symbolName, tags] = span;
  const line = Number(start),
    endLine = Number(end);
  if (
    !Number.isSafeInteger(line) ||
    !Number.isSafeInteger(endLine) ||
    line < 1 ||
    endLine < line
  )
    return null;
  const match: NamedMatch = { line, endLine, kind, symbolName };
  // The final JSON may itself contain tag-like text.
  const more = /(?:^|, )more (\{.*\})$/.exec(tags);
  if (more) {
    let extra: unknown;
    try {
      extra = JSON.parse(more[1]);
    } catch {
      return null;
    }
    if (!isRecord(extra)) return null;
    if (Array.isArray(extra.sites)) {
      if (!extra.sites.every(site => isRecord(site) && isInteger(site.line)))
        return null;
      match.sites = extra.sites.map(site => ({ line: site.line }));
    }
  }
  const fields = more ? tags.slice(0, more.index) : tags;
  for (const tag of fields.split(/, (?=at |through |via |source )/)) {
    if (tag.startsWith('path ')) match.path = tag.slice(5);
    if (tag.startsWith('at ')) {
      const sites = tag.slice(3).split('|');
      if (!sites.every(site => /^\d+(?::\d+)?$/.test(site))) return null;
      match.sites = sites.map(site => ({ line: Number.parseInt(site, 10) }));
    }
  }
  return match.sites ? match : null;
}

/** A declaration probed for its callees: one with a line. */
type Probe = Declaration & { line: number };

/** A callee an answer names: its file, name and definition line, and the call sites that reach it. */
interface Callee {
  file: string;
  name: string;
  line: number;
  sites: number[];
}

type AmbiguousDefinition = NonNullable<
  UnansweredProbe['ambiguousDefinitions']
>[number];

/** One probe's answer: the callees it confirmed and, when the server left it incomplete, why. */
interface CalleeAnswer {
  callees?: Map<string, Callee>;
  unanswered?: string[];
  ambiguous?: AmbiguousDefinition[];
  /** The read policy hid some locations (outside the allowed roots, or a credential file by name). */
  withheld?: boolean;
  /** The server's definitions before the graph placed them: kept by the graph cache when the answer is complete. */
  raw?: RawCallee[];
}

/** The server's answer before the graph's declarations place it: incomplete (why), or every definition it named. */
type RawAnswer =
  | { unanswered: string[] }
  | {
      callees: RawCallee[];
      withheld: boolean;
      unreadable: boolean;
      /** Which provider answered: `ide` answers confirm edges in-run but are never cached under CLI server route keys. */
      level: 'server' | 'ide';
      /** Reasons the answer may miss callees: what it found confirms, what it lacks refutes nothing. */
      incomplete?: string[];
    };

// Partial reasons whose answer still places every location it names. `complete`: the gap holds no graph file
// (withheld locations lie outside every allowed root, as the graph's own listing does). `incomplete`: the
// server's analysis had errors that may hide callees (`118 error diagnostics … may hide uses elsewhere`), so a
// found callee is confirmed but a graph edge it lacks is not a disagreement.
const KEEPS_FOUND: Record<string, 'complete' | 'incomplete'> = {
  locationsWithheld: 'complete',
  documentAnalysisErrors: 'incomplete',
};

/** Definition lines by `file#name`: the declaration id at each line, null where two declarations share it. */
type Definitions = Map<string, Map<number, string | null>>;

const lastName = (name: string | undefined) =>
  (name ?? '').split('.').pop()!.replace(/@\d+$/, '');
const keyOf = (file: string, name: string | undefined) =>
  `${file}#${lastName(name)}`;
// The tool distinguishes a complete empty answer (noLocations) from an unavailable one.
export function lspReasons(data: LspData) {
  return [
    ...new Set([
      ...(data.partialReasons ?? []),
      ...(data.errorCode ? [data.errorCode] : []),
      ...(data.category && data.category !== 'noLocations'
        ? [data.category]
        : []),
      ...(data.isPartial && !data.partialReasons?.length && !data.category
        ? ['partial']
        : []),
    ]),
  ];
}

// The graph's declaration starts at its node's first line (a C++ `template <...>`, a Java `@Annotation`, a C#
// `[Attribute]`, a decorator), so lspSearch finds the name below that line and reports `lineDeviation` with
// `foundAtLine`. That answer is the probed declaration's own when `foundAtLine` lies inside the declaration's
// [line, endLine] and no rival line (`alternatives`) does; anything else resolved a different symbol: `movedSource`.
function movedOutside(
  resolved: LspData['resolvedSymbol'],
  { line, endLine }: { line: number; endLine?: number }
) {
  if (!resolved?.lineDeviation) return false;
  const last = endLine ?? line;
  const inside = (at: unknown) => isInteger(at) && at >= line && at <= last;
  return (
    !inside(resolved.foundAtLine) ||
    (resolved.alternatives ?? []).some(a => inside(a.foundAtLine))
  );
}

// A reason about the project or the server, not about one declaration: every later probe of that language would
// repeat it (measured: redis C, 1,485 probes all `noCompileDatabase`, 61 s; CUDA 379 s). `documentAnalysisErrors`
// is not one: the server answered for that document, and an answer whose callees all lie outside the graph is
// empty there too (measured: django, the first batch of five such answers stopped 553 probes that do find callees).
const SYSTEMIC: Record<string, (language: string) => string> = {
  noCompileDatabase: () =>
    'generate compile_commands.json in the project root (e.g. cmake -DCMAKE_EXPORT_COMPILE_COMMANDS=ON, or bear -- make), then rebuild',
  serverUnanswered: l =>
    `the ${l} language server did not answer: check that it starts (octocode-graph preflight <dir>), then rebuild`,
  serverUnhealthy: l =>
    `the ${l} language server is unhealthy: check that it starts (octocode-graph preflight <dir>), then rebuild`,
  serverMissing: l =>
    `install a ${l} language server (octocode-graph preflight <dir>), then rebuild`,
  serverUnavailable: l =>
    `install or configure a ${l} language server (octocode-graph preflight <dir>), then rebuild`,
};

// The rule: a language's first batch is the full set of requests lspSearch takes at once (its own batch limit),
// so it samples the language's declarations without any count chosen here. When every answer of it carries a
// systemic reason, the cause is the project or the server and the rest of that language is not probed; any
// answered probe, or a non-systemic gap, keeps probing.
function systemicReason(answers: readonly CalleeAnswer[]) {
  if (!answers.length) return null;
  const count = new Map<string, number>();
  for (const a of answers) {
    // Active indexing or syntax-fallback indexing is transient, never a permanent systemic halt.
    if (a.unanswered?.includes('languageServerIndexing')) return null;
    const reason = a.unanswered?.find(r => r in SYSTEMIC);
    // An answer that found callees shows the server works for this language.
    if (!reason || a.callees?.size) return null;
    count.set(reason, (count.get(reason) ?? 0) + 1);
  }
  return [...count].sort((a, b) => b[1] - a[1])[0][0];
}

// Each returned declaration is identified by file, name and line, and may introduce an unindexed declaration.
// Locations the read policy withheld (outside every allowed root, or a credential file by name) are never graph
// files: the graph is listed through the same policy. An answer whose only gap is withheld locations is therefore
// complete for the graph; `withheld` keeps the omission counted (callStats.withheld).
function rawCallees(
  rowPages: ToolResult[],
  base: string,
  span: { line: number; endLine?: number }
): RawAnswer {
  if (!rowPages.length || rowPages.some(p => !p?.data))
    return { unanswered: ['missingResult'] };
  // Every row has data (checked above): lspSearch row data.
  const rows = rowPages.map(p => p.data as LspData);
  const reasons = [...new Set(rows.flatMap(lspReasons))];
  // Explicit T5 guard: Tree-sitter syntax or text fallback rows are never confirmed semantic LSP evidence.
  if (rows.some(d => d.lsp?.level === 'syntax' || d.lsp?.level === 'text')) {
    const fellBackReasons = rows
      .map(d => d.lsp?.fellBackFrom?.reason)
      .filter((r): r is string => typeof r === 'string' && r.length > 0);
    const combined = [...new Set([...reasons, ...fellBackReasons])];
    return { unanswered: combined.length ? combined : ['syntaxFallback'] };
  }
  if (rows.some(d => movedOutside(d.resolvedSymbol, span)))
    return { unanswered: [...reasons, 'movedSource'] };
  const partial = rows.some(d => d.isPartial) || reasons.length > 0;
  if (
    partial &&
    (rows.some(
      d => d.errorCode || (d.isPartial && !d.partialReasons?.length)
    ) ||
      reasons.some(r => !(r in KEEPS_FOUND)))
  ) {
    return { unanswered: reasons.length ? reasons : ['partial'] };
  }
  // Past the check above, every reason of a partial answer keeps the locations it found (KEEPS_FOUND).
  const incomplete = reasons.filter(r => KEEPS_FOUND[r] === 'incomplete');
  const callees: RawCallee[] = [];
  let unreadable = false;
  for (const d of rows)
    for (const group of d.files ?? [])
      for (const row of group.matches ?? []) {
        const match = lspMatch(row);
        if (!match || !isNamedAt(match)) {
          unreadable = true;
          continue;
        }
        callees.push({
          path: resolve(base, match.path ?? group.path),
          symbolName: match.symbolName,
          line: match.line,
          sites: match.sites ?? [],
        });
      }
  return {
    callees,
    withheld: reasons.includes('locationsWithheld'),
    unreadable,
    level: rows.some(d => d.lsp?.level === 'ide') ? 'ide' : 'server',
    ...(incomplete.length && { incomplete }),
  };
}

// The definitions an answer named, placed on the graph's declarations by file, name and line.
function placeCallees(
  { callees: named, withheld }: { callees: RawCallee[]; withheld: boolean },
  root: string,
  definitions: Definitions
): CalleeAnswer {
  const callees = new Map<string, Callee>(),
    ambiguous: AmbiguousDefinition[] = [];
  for (const match of named) {
    const file = relative(root, match.path);
    const key = keyOf(file, match.symbolName);
    const exact = definitions.get(key)?.get(match.line);
    if (exact === null) {
      ambiguous.push({
        file,
        name: match.symbolName,
        line: match.line,
        sites: match.sites,
      });
      continue;
    }
    addCallee(callees, exact ?? `${key}@${match.line}`, file, match);
  }
  const flag = withheld ? { withheld } : {};
  if (ambiguous.length)
    return {
      callees,
      unanswered: ['ambiguousDefinition'],
      ambiguous,
      ...flag,
    };
  return { callees, ...flag };
}

function calleesOf(
  rowPages: ToolResult[],
  root: string,
  definitions: Definitions,
  base: string,
  span: { line: number; endLine?: number }
): CalleeAnswer {
  const raw = rawCallees(rowPages, base, span);
  if ('unanswered' in raw) return raw;
  const placed = placeCallees(raw, root, definitions);
  const gaps = [
    ...(placed.unanswered ?? []),
    ...(raw.incomplete ?? []),
    ...(raw.unreadable ? ['unreadableCallee'] : []),
  ];
  if (gaps.length) return { ...placed, unanswered: gaps };
  // Only complete CLI server answers can be reused under CLI server route cache keys (never IDE bridge answers).
  return raw.withheld || raw.level === 'ide'
    ? placed
    : { ...placed, raw: raw.callees };
}

// The language a package manifest's own server reads (the languages lspSearch serves).
const MANIFEST_SOURCES: [string, RegExp][] = [
  ['Cargo.toml', /\.rs$/],
  ['package.json', /\.[cm]?[jt]sx?$/],
  ['pyproject.toml', /\.py$/],
  ['go.mod', /\.go$/],
];

/**
 * Starts the language server of each manifest kind the chunks have (one `documentSymbols` request on one of its
 * source files), so its start and project load overlap the graph phase instead of delaying the first LSP probe.
 * Failure only means the probes start the server themselves.
 */
export async function warmLanguageServers(
  root: string,
  chunkPaths: readonly string[],
  files: readonly string[],
  signal?: AbortSignal
) {
  if (signal?.aborted) return;
  const queries = MANIFEST_SOURCES.flatMap(([manifest, source]) => {
    const chunk = chunkPaths.find(p => existsSync(join(root, p, manifest)));
    if (chunk === undefined) return [];
    const prefix = chunk === '.' ? '' : `${chunk}/`;
    const file = files.find(f => f.startsWith(prefix) && source.test(f));
    return file
      ? [{ operation: 'documentSymbols', path: join(root, file) }]
      : [];
  });
  if (queries.length)
    await readResponse(
      'lspSearch',
      { queries },
      signal
        ? {
            run: (tool, input) =>
              octocode([tool, '--json', JSON.stringify(input)], {
                partial: true,
                signal,
              }),
          }
        : undefined
    ).catch(() => undefined);
}

// Merge call sites for one definition across pages.
function addCallee(
  out: Map<string, Callee>,
  key: string,
  file: string,
  m: Pick<RawCallee, 'symbolName' | 'line' | 'sites'>
) {
  const cur = out.get(key) ?? {
    file,
    name: lastName(m.symbolName),
    line: m.line,
    sites: [],
  };
  for (const line of (m.sites ?? []).map(s => s.line))
    if (isInteger(line) && !cur.sites.includes(line)) cur.sites.push(line);
  out.set(key, cur);
}

// One batch: the first response, then each row's own continuation chain, kept with its query.
async function probeBatch(
  batch: Probe[],
  root: string,
  definitions: Definitions,
  signal?: AbortSignal
) {
  signal?.throwIfAborted();
  const base = await nativeWorkspaceRoot();
  const run = signal
    ? (tool: string, input: unknown) =>
        octocode([tool, '--json', JSON.stringify(input)], {
          partial: true,
          signal,
        })
    : undefined;
  const first = await readResponse(
    'lspSearch',
    {
      queries: batch.map(x => ({
        operation: 'callees',
        path: join(root, x.file),
        symbolName: x.name,
        line: x.line,
      })),
    },
    run ? { run } : undefined
  );
  return Promise.all(
    batch.map(async (x, i): Promise<[Probe, CalleeAnswer]> => {
      const rows = (first.results ?? []).filter(r => r.index === i);
      const tail: ToolResult[] = [];
      for (const c of continuations({ results: rows }))
        tail.push(
          ...(
            await pagedTool(c.tool, c.input, run ? { run } : undefined)
          ).flatMap(p => p.results ?? [])
        );
      return [x, calleesOf([...rows, ...tail], root, definitions, base, x)];
    })
  );
}

/** The graph's own rows by key, which the LSP pass reads and extends. */
interface ProbeIndex {
  files: Map<string, FileNode>;
  symbolIds: Set<string>;
  /** The graph's own symbol rows by id, as the pass started. */
  nodes: Map<string, SymbolNode>;
  calls: Map<string, CallEdge[]>;
  definitions: Definitions;
}

/** The running counts of an LSP pass; every unanswered probe is listed. */
interface LspStats {
  lsp: string;
  probed: number;
  resolved: number;
  partialWithMatches: number;
  /** Answered probes whose answer omitted locations the read policy withheld. */
  withheld: number;
  both: number;
  graphOnly: number;
  lspOnly: number;
  /** Sources selected only for a receiver call no rule bound (receiverCallSources), counted in `total` too. */
  receiverSources: number;
  /** Sources a refresh carried over instead of probing again (carriedProbes). */
  carried: number;
  /** Declarations answered from the shared graph cache (graph-cache.ts) instead of a probe; counted in `resolved`. */
  cached: number;
  unanswered: UnansweredProbe[];
  /** Languages whose probing stopped after the first batch failed systemically (see `systemicReason`). */
  stopped: StoppedLanguage[];
  scope: string;
  total?: number;
}

/** A call edge the LSP pass adds: `test` is set only when its caller is test code. */

/** The `lsp` event: one batch's confirmed and added calls, the running counts and the probes newly unanswered. */
export interface LspEvent extends RunEvent {
  type: 'lsp';
  update: { source: string; target: string; via: CallEdge['via'] }[];
  added: CallEdge[];
  probed: number;
  resolved: number;
  total: number;
  stats: Omit<LspStats, 'unanswered'>;
  unansweredAdded: UnansweredProbe[];
}

// `answer.callees` is set: applyCallees runs only for answers with callees.
function applyCallees(
  D: GraphData,
  x: Probe,
  answer: CalleeAnswer,
  index: ProbeIndex,
  stats: LspStats
) {
  const update: LspEvent['update'] = [],
    added: CallEdge[] = [];
  const L = answer.callees!;
  const mine: CallEdge[] = index.calls.get(x.id) ?? [];
  const seen = new Set<string>();
  for (const c of mine) {
    seen.add(c.target);
    const hit = L.has(c.target);
    if (!hit && answer.unanswered) continue;
    c.via = hit ? 'both' : c.via === 'lsp' ? 'lsp' : 'graph';
    stats[hit ? 'both' : 'graphOnly']++;
    update.push({ source: c.source, target: c.target, via: c.via });
  }
  for (const [id, def] of L) {
    if (seen.has(id) || !index.files.has(def.file)) continue;
    if (!index.symbolIds.has(x.id)) {
      index.symbolIds.add(x.id);
      D.symbols.push({ ...x, calls: 0 });
    }
    stats.lspOnly++;
    const lines = def.sites.toSorted((a, b) => a - b);
    const e: CallEdge = {
      source: x.id,
      target: id,
      line: lines[0] ?? null,
      lines,
      count: Math.max(1, lines.length),
      confidence: 'high',
      resolution: ['lsp-callee'],
      via: 'lsp',
    };
    if (index.files.get(x.file)?.roles?.includes('test')) e.test = true;
    D.calls.push(e);
    mine.push(e);
    index.calls.set(x.id, mine);
    if (!index.symbolIds.has(id)) {
      index.symbolIds.add(id);
      D.symbols.push({
        id,
        file: def.file,
        name: def.name,
        kind: 'symbol',
        line: def.line,
        calls: 0,
        exported: false,
      });
    }
    added.push(e);
  }
  return { update, added };
}

// The functions holding a receiver call no rule bound (`client.open_document_and_wait(..)`, also the head of a chain row
// `client.open().await.expect`) whose method name the repository declares: the language server types that receiver
// when it resolves the function's own calls. `rows` carry root-relative caller ids; a name nothing here declares (a
// std method such as `len`) selects nothing, and neither does a receiver whose spelled type (`receiverType`) no file
// here declares: a method of a std or external type (`seen: HashSet<_>`, then `seen.insert(x)`).
export function receiverCallSources(
  rows: Iterable<{ from: string; targetName: string; receiverType?: string }>,
  declared: ReadonlySet<string>,
  types: ReadonlySet<string>
) {
  const sources = new Set<string>();
  for (const { from, targetName, receiverType } of rows) {
    const head = targetName.split('(')[0];
    const member =
      /^[\p{L}_$][\p{L}\p{N}_$]*\.([\p{L}_$][\p{L}\p{N}_$]*)$/u.exec(head);
    if (!member || !declared.has(member[1])) continue;
    const type =
      receiverType && !targetName.includes('(')
        ? receiverType.split('<')[0].split('::').at(-1)!.trim()
        : null;
    if (type && !types.has(type)) continue;
    sources.add(from);
  }
  return sources;
}

// A probe answered in full: the next refresh may carry the answer over (carriedProbes).
function markProbed(D: GraphData, index: ProbeIndex, x: Declaration) {
  // A symbol this pass added (a callee it reported) is not in `nodes`: look it up once.
  let node = index.nodes.get(x.id) ?? D.symbols.find(s => s.id === x.id);
  if (!node) {
    node = { ...x, calls: 0 };
    D.symbols.push(node);
    index.symbolIds.add(x.id);
  }
  index.nodes.set(x.id, node);
  node.probed = true;
}

/** A previous run's answers a refresh keeps: the probed functions and the calls the server confirmed or added. */
export interface CarriedProbes {
  sources: ReadonlySet<string>;
  calls: readonly CallEdge[];
}

/**
 * The answers of `previous` that still hold: a function the server answered in full, whose file is not `touched` and
 * none of whose answered calls lands in a touched file (an edit there can move or remove the declaration it resolved
 * to). Everything else is probed again.
 */
export function carriedProbes(
  previous: Pick<GraphData, 'symbols' | 'calls'>,
  touched: (file: string) => boolean
): CarriedProbes {
  const answered = Map.groupBy(
    previous.calls.filter(c => c.via === 'lsp' || c.via === 'both'),
    c => c.source
  );
  const sources = new Set<string>();
  const calls: CallEdge[] = [];
  for (const s of previous.symbols) {
    if (!s.probed || touched(s.file)) continue;
    const mine = answered.get(s.id) ?? [];
    if (mine.some(c => touched(c.target.split('#')[0]))) continue;
    sources.add(s.id);
    calls.push(...mine);
  }
  return { sources, calls };
}

// Apply carried answers: a call the graph has becomes `both`, a call only the server reported is added back.
function applyCarried(
  D: GraphData,
  carried: CarriedProbes,
  index: ProbeIndex,
  stats: LspStats
) {
  const update: LspEvent['update'] = [],
    added: CallEdge[] = [];
  for (const e of carried.calls) {
    const mine = index.calls.get(e.source) ?? [];
    const known = mine.find(c => c.target === e.target);
    if (known) {
      if (known.via === 'graph') {
        known.via = 'both';
        stats.both++;
        update.push({
          source: known.source,
          target: known.target,
          via: known.via,
        });
      }
      continue;
    }
    if (e.via !== 'lsp' || !index.files.has(e.target.split('#')[0])) continue;
    const copy: CallEdge = { ...e };
    D.calls.push(copy);
    mine.push(copy);
    index.calls.set(e.source, mine);
    stats.lspOnly++;
    added.push(copy);
  }
  for (const id of carried.sources) {
    const node = index.nodes.get(id);
    if (node) node.probed = true;
  }
  stats.carried = carried.sources.size;
  return { update, added };
}

export interface LspOptions {
  root: string;
  emit: Emit;
  signal?: AbortSignal;
  declarations?: Iterable<Declaration>;
  mode?: LspMode;
  jobs?: number;
  batchSize?: number;
  /** Functions holding a receiver call no rule bound that names a method declared here (receiverCallSources). */
  receiverSources?: Iterable<string>;
  /** A refresh's answers from the previous run that still hold (carriedProbes): applied, never probed again. */
  carried?: CarriedProbes;
  /** The shared cache of answers (graph-cache.ts): answered declarations are applied, never probed again. */
  cache?: ProbeCache | null;
}

// LSP was requested and some or all probes went unanswered: the saved coverage says so instead of staying silent.
const LSP_COVERAGE = {
  unanswered: ['unavailable', 'lspUnanswered'],
  partial: ['partial', 'lspPartial'],
} as const;

function markCoverage(D: GraphData, stats: LspStats) {
  if (stats.lsp !== 'unanswered' && stats.lsp !== 'partial') return;
  const [lsp, reason] = LSP_COVERAGE[stats.lsp];
  D.coverage.lsp = lsp;
  for (const part of [D.coverage, D.snapshot]) {
    part.isPartial = true;
    part.partialReasons = [
      ...new Set([...(part.partialReasons ?? []), reason]),
    ];
  }
}

export async function lspPhase(
  D: GraphData,
  {
    root,
    emit,
    signal,
    declarations = [],
    mode = 'smart',
    jobs = 8,
    batchSize = 1,
    receiverSources = [],
    carried,
    cache,
  }: LspOptions
): Promise<CallStats> {
  // Every probe the server left unanswered is listed (never only counted), so it can be retried or reported.
  const stats: LspStats = {
    lsp: 'pending',
    probed: 0,
    resolved: 0,
    partialWithMatches: 0,
    withheld: 0,
    both: 0,
    graphOnly: 0,
    lspOnly: 0,
    receiverSources: 0,
    carried: 0,
    cached: 0,
    unanswered: [],
    stopped: [],
    scope:
      mode === 'all'
        ? 'all callable declarations'
        : 'functions in hub files, sources of calls bound between chunks, and functions holding a receiver call no rule bound to a method declared here',
  };
  const hubs = new Set(D.hubFiles);
  // Every source of a call bound between chunks, whatever its confidence: on the 3,516-file native workspace,
  // skipping the 1,221 sources bound only by exact crate paths lost 1,121 calls only the language server sees
  // (inside macros, on receivers).
  const cross = new Set(D.calls.filter(c => c.crossChunk).map(c => c.source));
  const symbols = new Map<string, Declaration>(D.symbols.map(s => [s.id, s]));
  for (const d of declarations) symbols.set(d.id, d);
  const receiver = new Set(receiverSources);
  const probe = [...symbols.values()].filter(
    (s): s is Probe =>
      isInteger(s.line) &&
      isCallableKind(s.kind) &&
      (mode === 'all' ||
        hubs.has(s.file) ||
        cross.has(s.id) ||
        receiver.has(s.id)) &&
      !carried?.sources.has(s.id)
  );
  if (mode !== 'all')
    stats.receiverSources = probe.filter(
      s => !hubs.has(s.file) && !cross.has(s.id)
    ).length;
  emit({ type: 'progress', phase: 'lsp', done: 0, total: probe.length });
  if (!probe.length && !carried?.sources.size)
    return {
      ...stats,
      lsp: `skipped: no callable declarations in scope (${stats.scope})`,
    };
  stats.total = probe.length;
  const index: ProbeIndex = {
    files: new Map(D.files.map(f => [f.id, f])),
    symbolIds: new Set(D.symbols.map(s => s.id)),
    nodes: new Map(D.symbols.map(s => [s.id, s])),
    calls: Map.groupBy(D.calls, call => call.source),
    definitions: new Map(),
  };
  for (const symbol of symbols.values()) {
    if (!isInteger(symbol.line)) continue;
    const key = keyOf(symbol.file, symbol.name);
    const lines =
      index.definitions.get(key) ?? new Map<number, string | null>();
    lines.set(
      symbol.line,
      lines.has(symbol.line) && lines.get(symbol.line) !== symbol.id
        ? null
        : symbol.id
    );
    index.definitions.set(key, lines);
  }
  const size = batchSize;
  // Every probe's definition lines are indexed above.
  const unique = probe.filter(x => {
    if (index.definitions.get(keyOf(x.file, x.name))!.get(x.line) !== null)
      return true;
    stats.unanswered.push({
      id: x.id,
      file: x.file,
      symbol: x.name,
      line: x.line,
      reasons: ['ambiguousSource'],
    });
    return false;
  });
  const ambiguous = probe.length - unique.length;
  const known = cache
    ? await cache.lookup(unique)
    : new Map<string, RawCallee[]>();
  const asked = unique.filter(x => !known.has(x.id));
  // Batches never mix languages: one server answers each, and the first of a language decides whether to go on.
  const languageOf = (x: Probe) =>
    index.files.get(x.file)?.language ?? extname(x.file).slice(1);
  const byLanguage = Map.groupBy(asked, languageOf);
  const first: { language: string; batch: Probe[] }[] = [];
  const rest: { language: string; batch: Probe[] }[] = [];
  for (const [language, list] of byLanguage)
    for (let i = 0; i < list.length; i += size)
      (i ? rest : first).push({ language, batch: list.slice(i, i + size) });
  const skippedProbes = () =>
    stats.stopped.reduce((n, stop) => n + stop.skipped, 0);
  let sentUnanswered = 0;
  function publish(update: LspEvent['update'], added: CallEdge[]) {
    const { unanswered, ...counts } = stats;
    const unansweredAdded = unanswered.slice(sentUnanswered);
    sentUnanswered = unanswered.length;
    const event: LspEvent = {
      type: 'lsp',
      update,
      added,
      probed: stats.probed,
      resolved: stats.resolved,
      total: probe.length,
      stats: counts,
      unansweredAdded,
    };
    emit(event);
    emit({
      type: 'progress',
      phase: 'lsp',
      done: stats.probed + stats.cached + ambiguous + skippedProbes(),
      total: probe.length,
    });
  }
  if (carried?.sources.size) {
    const r = applyCarried(D, carried, index, stats);
    publish(r.update, r.added);
  } else if (ambiguous && !known.size) publish([], []);
  function applyAnswers(
    answers: Iterable<[Probe, CalleeAnswer]>,
    cached: boolean
  ) {
    const update: LspEvent['update'] = [],
      added: CallEdge[] = [];
    for (const [x, answer] of answers) {
      if (cached) stats.cached++;
      else stats.probed++;
      if (answer.withheld) stats.withheld++;
      if (answer.unanswered) {
        stats.unanswered.push({
          id: x.id,
          file: x.file,
          symbol: x.name,
          line: x.line,
          reasons: answer.unanswered,
          ...(answer.ambiguous && { ambiguousDefinitions: answer.ambiguous }),
        });
        if (!answer.callees?.size) continue;
        stats.partialWithMatches++;
      } else {
        stats.resolved++;
        markProbed(D, index, x);
      }
      if (answer.raw) cache?.store(x, answer.raw);
      const r = applyCallees(D, x, answer, index, stats);
      update.push(...r.update);
      added.push(...r.added);
    }
    publish(update, added);
  }
  if (known.size) {
    const answers: [Probe, CalleeAnswer][] = [];
    for (const x of unique) {
      const callees = known.get(x.id);
      if (callees)
        answers.push([
          x,
          placeCallees({ callees, withheld: false }, root, index.definitions),
        ]);
    }
    applyAnswers(answers, true);
  }
  // Half the cores: the language server bounds throughput (measured on 3,516 Rust files: 154 s with 6 workers,
  // 164 s with 12), and the rest stay for the server itself.
  const halted = new Map<string, string>();
  async function runBatch({
    language,
    batch,
  }: {
    language: string;
    batch: Probe[];
  }) {
    const stoppedFor = halted.get(language);
    if (signal?.aborted || stoppedFor) {
      for (const x of batch)
        stats.unanswered.push({
          id: x.id,
          file: x.file,
          symbol: x.name,
          line: x.line,
          reasons: [stoppedFor ?? 'cancelled'],
        });
      if (stoppedFor)
        stats.stopped.find(s => s.language === language)!.skipped +=
          batch.length;
      publish([], []);
      return;
    }
    const answers = await probeBatch(
      batch,
      root,
      index.definitions,
      signal
    ).catch((error: unknown) =>
      batch.map((x): [Probe, CalleeAnswer] => [
        x,
        {
          unanswered: [
            signal?.aborted
              ? 'cancelled'
              : `callFailed: ${errorMessage(error).split('\n')[0]}`,
          ],
        },
      ])
    );
    applyAnswers(answers, false);
    if (!first.some(f => f.batch === batch)) return;
    const reason = systemicReason(answers.map(([, a]) => a));
    if (!reason) return;
    halted.set(language, reason);
    const action = SYSTEMIC[reason](language);
    stats.stopped.push({ language, reason, skipped: 0, action });
    emit({
      type: 'note',
      level: 'warn',
      text: `LSP ${language}: ${reason} on every probe of the first batch; the rest of the language is not probed. To fix: ${action}`,
    });
  }
  // Half the cores: the language server bounds throughput (measured on 3,516 Rust files: 154 s with 6 workers,
  // 164 s with 12), and the rest stay for the server itself. First batches run first, so a language that fails
  // systemically is known before its remaining batches start.
  const workers = Math.max(1, Math.floor(jobs / 2));
  await pool(first, workers, runBatch);
  await pool(rest, workers, runBatch);
  await cache?.flush();
  D.coverage.calls = D.calls.length;
  if (stats.probed + stats.cached + skippedProbes() < unique.length)
    stats.lsp = 'cancelled';
  else if (!stats.unanswered.length) stats.lsp = 'ok';
  else
    stats.lsp =
      stats.resolved || stats.partialWithMatches ? 'partial' : 'unanswered';
  markCoverage(D, stats);
  return { mode: 'both', ...stats };
}
