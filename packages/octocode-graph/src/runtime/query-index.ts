// The query index over one data.json: the weighted file graph (graph-model.ts CSR, production edges unless
// tests), per-pair evidence (import lines, symbol calls) and the symbol table, built once per D and mode. Argument
// resolution lives here too: a file is a root-relative path, a unique suffix or a node id; a symbol is file#name or
// a bare name. Ambiguity is an error carrying every candidate, never a guess.
import {
  RelationIndex,
  type Observation,
  type Relation,
} from '../relations.ts';
import { callEvidence, csr, fileEdges, type Graph } from '../graph-model.ts';
import { scc, type Components } from '../algorithms.ts';
import {
  keeps,
  loadOf,
  loadOfKind,
  strengthOf,
  type Load,
  type LoadMode,
} from '../loads.ts';
import type {
  CallEdge,
  FileNode,
  GraphData,
  GraphEdge,
  WeightedEdge,
} from './types.ts';
import { absOf, fileOf, rootOf } from '../ids.ts';

/** A saved graph as queries read it: an export may predate any field, so every one is optional. */
export type QueryData = Partial<GraphData>;

/**
 * Which edges a query walks: test-only edges, imports only, or also edges backed only by name-bound calls. `load`
 * walks imports that run: `runtime` drops type-only imports, `eager` also drops lazy ones (dynamic import()).
 */
export interface QueryMode {
  tests?: boolean;
  imports?: boolean;
  weak?: boolean;
  load?: LoadMode | null;
}

/** A call between two files, as pair evidence lists it. */
export interface CallEvidence {
  source: string;
  target: string;
  lines: number[];
  via: string;
  confidence: string;
  count: number;
}

export interface PairEvidence {
  imports: number[];
  /** The import kinds behind the pair (static-import, type-import, dynamic-import, …) and when they take effect. */
  kinds: string[];
  /** The lines of each import kind, when the build recorded them. */
  kindLines: Record<string, number[]>;
  /** The load the engine stated per kind, when it did. */
  loads: Record<string, Load>;
  load: Load | null;
  calls: CallEvidence[];
}

export interface SymbolInfo {
  id: string;
  file: string;
  name: string;
  line: number | null;
  endLine?: number;
  exported?: boolean;
  kind: string;
}

export interface SymbolTable {
  byId: Map<string, SymbolInfo>;
  byName: Map<string, string[]>;
}

/** Query index for one data object and mode. Members built on first use. */
export interface QueryIndex {
  readonly D: QueryData;
  readonly tests: boolean;
  readonly imports: boolean;
  readonly weak: boolean;
  readonly load: LoadMode | null;
  readonly ids: string[];
  readonly file: Map<string, FileNode>;
  readonly root: string;
  readonly G: Graph;
  readonly edge: Map<string, WeightedEdge>;
  byBasename(): Map<string, string[]>;
  byAbsolutePath(): Map<string, string>;
  relations(): RelationIndex;
  runtimeProviders(): Record<string, unknown>[];
  measurements(): ReturnType<typeof measurements>;
  callsBy(endpoint: 'source' | 'target'): Map<string, CallEdge[]>;
  evidence(): Map<string, PairEvidence>;
  symbols(): SymbolTable;
  components(): Components;
}

const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** An argument as text: absent is empty. Arguments come from tokenized query text or validated JSON. */
export const textOf = (value: unknown) =>
  typeof value === 'string'
    ? value
    : value == null
      ? ''
      : JSON.stringify(value);
const pairKey = (u: string, v: string) => `${u}\0${v}`;
const cache = new WeakMap<QueryData, ReturnType<typeof savedIndex>>();

/** A query the graph cannot answer as asked; `candidates` lists every re-runnable argument. */
export class QueryError extends Error {
  readonly candidates: string[];
  readonly arg: string | null;
  /** The `:line[:column]` suffix of an ambiguous source location, kept on each candidate. */
  anchor: string | undefined;
  /** A symbol the argument resolves to, with why: the query is re-run on it and the answer says "read as". */
  readonly redirect: { to: string; note: string } | undefined;

  constructor(
    message: string,
    {
      candidates = [],
      arg = null,
      anchor,
      redirect,
    }: {
      candidates?: string[];
      arg?: string | null;
      anchor?: string;
      redirect?: { to: string; note: string };
    } = {}
  ) {
    super(message);
    this.candidates = candidates;
    this.arg = arg;
    this.anchor = anchor;
    this.redirect = redirect;
  }
}

function memo<T>(fn: () => T): () => T {
  let value: T;
  let done = false;
  return () => {
    if (!done) {
      value = fn();
      done = true;
    }
    return value;
  };
}

function append<K, V>(map: Map<K, V[]>, key: K, value: V) {
  const items = map.get(key);
  if (items) items.push(value);
  else map.set(key, [value]);
}

const linesOf = (x: { lines?: number[]; line?: number | null }) =>
  x.lines ?? (x.line ? [x.line] : []);
export const callRow = (c: CallEdge): CallEvidence => ({
  source: c.source,
  target: c.target,
  lines: linesOf(c),
  via: c.via ?? 'graph',
  confidence: c.confidence ?? 'medium',
  count: c.count ?? 1,
});

// u→v evidence: import lines and the symbol-level calls between the two files.
function pairEvidence(D: QueryData, tests: boolean) {
  const by = new Map<string, PairEvidence>();
  const at = (u: string, v: string) => {
    const key = pairKey(u, v);
    let found = by.get(key);
    if (!found)
      by.set(
        key,
        (found = {
          imports: [],
          kinds: [],
          kindLines: {},
          loads: {},
          load: null,
          calls: [],
        })
      );
    return found;
  };
  for (const e of D.imports ?? [])
    if (tests || !e.test) {
      const pair = at(e.source, e.target);
      for (const line of linesOf(e)) pair.imports.push(line);
      for (const kind of e.resolution ?? [])
        if (!pair.kinds.includes(kind)) pair.kinds.push(kind);
      for (const [kind, lines] of Object.entries(e.kindLines ?? {}))
        (pair.kindLines[kind] ??= []).push(...lines);
      Object.assign(pair.loads, e.loads);
      pair.load = loadOf(pair.kinds, pair.loads);
    }
  for (const c of D.calls ?? []) {
    const [u, v] = [fileOf(c.source), fileOf(c.target)];
    if (u !== v && (tests || !c.test)) at(u, v).calls.push(callRow(c));
  }
  return by;
}

const shortName = (name: string) => name.slice(name.lastIndexOf('.') + 1);

// Every symbol: declared rows, plus call endpoints the declarations do not list (stitched or external targets).
function symbolTable(D: QueryData): SymbolTable {
  const byId = new Map<string, SymbolInfo>();
  for (const s of D.symbols ?? [])
    byId.set(s.id, {
      id: s.id,
      file: s.file ?? fileOf(s.id),
      name: s.name ?? s.id.split('#').slice(1).join('#'),
      line: s.line ?? 1,
      ...(s.endLine != null && { endLine: s.endLine }),
      kind: s.kind ?? 'symbol',
      exported: s.exported,
    });
  for (const c of D.calls ?? [])
    for (const id of [c.source, c.target]) {
      if (byId.has(id) || !id.includes('#')) continue;
      byId.set(id, {
        id,
        file: fileOf(id),
        name: id.split('#').slice(1).join('#'),
        line: null,
        kind: 'symbol',
      });
    }
  const byName = new Map<string, string[]>();
  for (const s of byId.values()) {
    const short = shortName(s.name);
    for (const k of new Set([s.name, short])) append(byName, k, s.id);
  }
  return { byId, byName };
}

function* relations(
  D: QueryData,
  files: Map<string, FileNode>,
  { tests, weak, load }: Required<QueryMode>
): Generator<Relation> {
  for (const edge of D.enrichment?.relations ?? [])
    if (tests || !edge.test) yield edge;
  for (const s of D.symbols ?? []) {
    if (files.has(s.file))
      yield {
        relation: 'DEFINES',
        source: s.file,
        target: s.id,
        path: s.file,
        lines: linesOf(s),
      };
  }
  const kinds: [string, GraphEdge[] | undefined][] = [
    ['IMPORTS', D.imports],
    ['CALLS', D.calls],
  ];
  for (const [kind, rows] of kinds)
    for (const edge of rows ?? []) {
      if (
        (!tests && edge.test) ||
        (kind === 'CALLS' && !weak && callEvidence(edge) < 1) ||
        (kind === 'IMPORTS' &&
          load &&
          !keeps(
            load,
            loadOf(edge.resolution, 'loads' in edge ? edge.loads : undefined)
          ))
      )
        continue;
      const path = fileOf(edge.source);
      if (!files.has(path) || !files.has(fileOf(edge.target))) continue;
      yield { ...edge, relation: kind, path, lines: linesOf(edge) };
    }
}

// Languages whose modules load through imports (JS/TS, Python): an import of theirs that loads at run time or never
// (eager, deferred, type, unknown). Every other language binds at compile time (Go packages, Java, C# and Scala
// namespaces, Rust crates, C includes): a resolved call there is a dependency even with no import between the files,
// and a language with no import edge at all (one the engine links no imports for) is among them.
function moduleLoading(D: QueryData, files: Map<string, FileNode>) {
  const languages = new Set<string>();
  for (const e of D.imports ?? []) {
    const load = loadOf(e.resolution, e.loads);
    const language = files.get(e.source)?.language;
    if (language && load !== 'compile' && load !== 'data')
      languages.add(language);
  }
  return languages;
}

// Index references only, independently of walk flags. Profiles already provide a file
// rollup, so including their function rows here would count the same samples twice.
function measurements(D: QueryData, providers: Record<string, unknown>[]) {
  const byFile = new Map<string, Observation[]>();
  const workloads = new Map<string, string | undefined>();
  if (!providers.length) return { byFile, workloads };
  for (const p of providers) {
    if (typeof p.file !== 'string' || typeof p.workload !== 'string') continue;
    // A manifest can repeat an artifact. Never assign a measurement to an arbitrary workload.
    workloads.set(
      p.file,
      workloads.has(p.file) && workloads.get(p.file) !== p.workload
        ? undefined
        : p.workload
    );
  }
  for (const edge of D.enrichment?.relations ?? []) {
    if (
      edge.relation !== 'EXECUTES_FILE' &&
      edge.relation !== 'COVERS' &&
      !(
        edge.relation === 'SAMPLED' &&
        (edge.details as { level?: unknown } | undefined)?.level === 'file'
      )
    )
      continue;
    const rows = byFile.get(edge.target) ?? [];
    rows.push(edge);
    byFile.set(edge.target, rows);
  }
  return { byFile, workloads };
}

// File and symbol identity belongs to the saved graph. Evidence and weights vary only
// with test inclusion. Each filtered walk owns its adjacency and connected components.
function savedIndex(D: QueryData) {
  const files = D.files ?? [];
  const root = rootOf(D);
  const ids = files.map(f => f.id);
  const file = new Map(files.map(f => [f.id, f]));
  const runtimeProviders = memo(() =>
    (D.enrichment?.providers ?? []).filter(p =>
      [
        'otlp-json',
        'llvm-cov',
        'v8-coverage',
        'cpuprofile',
        'heapprofile',
      ].includes(String(p.format))
    )
  );
  const shared = {
    runtimeProviders,
    measurements: memo(() => measurements(D, runtimeProviders())),
    D,
    ids,
    file,
    root,
    byBasename: memo(() =>
      Map.groupBy(ids, id => id.slice(id.lastIndexOf('/') + 1))
    ),
    byAbsolutePath: memo(
      () =>
        new Map(
          files.flatMap(f =>
            root && f.kind !== 'package'
              ? [[absOf(root, f.id), f.id] as const]
              : []
          )
        )
    ),
    symbols: memo(() => symbolTable(D)),
  };
  const loading = memo(() => moduleLoading(D, file));
  function scope(tests: boolean) {
    const calls = new Map<string, Map<string, CallEdge[]>>();
    const evidence = memo(() => pairEvidence(D, tests));
    const weighted = memo(() =>
      fileEdges({ imports: D.imports ?? [], calls: D.calls ?? [] }, tests)
    );
    const modes = new Map<string, QueryIndex>();
    return (
      imports: boolean,
      weak: boolean,
      load: LoadMode | null
    ): QueryIndex => {
      const key = `${imports}:${weak}:${load}`;
      const cached = modes.get(key);
      if (cached) return cached;
      const mode = { tests, imports, weak, load };
      const edges = memo(() => {
        // Older saved weights have no load. Recompute from native witnesses for
        // load filters and to exclude test contributions from mixed pairs.
        const all =
          !load && (tests || !(D.imports || D.calls)) && D.fileEdges
            ? D.fileEdges
            : weighted();
        const kept: WeightedEdge[] = [];
        for (const edge of all) {
          if (!tests && edge.test) continue;
          let e = edge;
          if (e.imports) {
            if (load && (!e.load || !keeps(load, e.load))) continue;
          } else {
            if (imports || (!weak && e.strong === false)) continue;
            if (load) {
              // Calls alone can bind compile-time dependencies, never module loads.
              if (loading().has(file.get(e.source)?.language ?? '')) continue;
              e = { ...e, load: 'compile' };
            }
          }
          kept.push(e.test ? { ...e, test: false } : e);
        }
        return kept;
      });
      const graph = memo(() => csr(ids, edges()));
      const pairs = memo(
        () => new Map(edges().map(e => [pairKey(e.source, e.target), e]))
      );
      const index: QueryIndex = {
        ...shared,
        ...mode,
        get G() {
          return graph();
        },
        get edge() {
          return pairs();
        },
        relations: memo(
          () =>
            new RelationIndex(
              ['DEFINES', 'IMPORTS', 'CALLS', ...(D.enrichment?.kinds ?? [])],
              relations(D, file, mode)
            )
        ),
        callsBy(endpoint) {
          let bySymbol = calls.get(endpoint);
          if (!bySymbol) {
            bySymbol = new Map();
            for (const call of D.calls ?? [])
              if (tests || !call.test) append(bySymbol, call[endpoint], call);
            calls.set(endpoint, bySymbol);
          }
          return bySymbol;
        },
        evidence,
        components: memo(() => scc(graph())),
      };
      modes.set(key, index);
      return index;
    };
  }
  return { production: scope(false), tests: scope(true) };
}

export function indexOf(
  D: QueryData,
  { tests = false, imports = false, weak = false, load = null }: QueryMode = {}
) {
  let saved = cache.get(D);
  if (!saved) cache.set(D, (saved = savedIndex(D)));
  return (tests ? saved.tests : saved.production)(imports, weak, load);
}

/** Change only the load filter, retaining the caller's choice of evidence. */
export function withLoad(I: QueryIndex, load: LoadMode | null) {
  return indexOf(I.D, {
    tests: I.tests,
    imports: I.imports,
    weak: I.weak,
    load,
  });
}

export const edgeOf = (I: QueryIndex, u: string, v: string) =>
  I.edge.get(pairKey(u, v)) ?? null;
export const evidenceOf = (I: QueryIndex, u: string, v: string) =>
  I.evidence().get(pairKey(u, v)) ?? {
    imports: [],
    kinds: [],
    kindLines: {},
    loads: {},
    load: null,
    calls: [],
  };

/** The first line of u→v's imports whose kind passes `keep`; null when the build recorded no lines per kind. */
export function importLine(
  I: QueryIndex,
  u: string,
  v: string,
  keep: (load: Load) => boolean
) {
  const ev = evidenceOf(I, u, v);
  const lines = Object.entries(ev.kindLines).flatMap(([kind, at]) => {
    const load = loadOfKind(kind, ev.loads);
    return load && keep(load) ? at : [];
  });
  return lines.length ? Math.min(...lines) : null;
}

// The first evidence line of u→v in u, for a row's location: the first import of the kind that decides the pair's
// load (so a hop marked deferred cites its import()), else the first import or call site.
export function evidenceLine(I: QueryIndex, u: string, v: string) {
  const ev = evidenceOf(I, u, v);
  // The import that decides the pair's load (its strongest kind): never an `import type` beside an `import()`.
  const decided = ev.load;
  const deciding = decided
    ? importLine(I, u, v, l => strengthOf(l) === strengthOf(decided))
    : null;
  if (deciding !== null) return deciding;
  let earliest = Infinity;
  for (const line of ev.imports)
    if (Number.isInteger(line) && line < earliest) earliest = line;
  for (const call of ev.calls)
    for (const line of call.lines)
      if (Number.isInteger(line) && line < earliest) earliest = line;
  return earliest === Infinity ? 1 : earliest;
}

// A path written from a directory above the root (`src/cli.ts` from the package of a `src` build): led by the
// root's own trailing directories, the rest is the graph file it names. Never a guess: the same file on disk.
function underRoot(I: QueryIndex, path: string) {
  const parts = I.root.split(/[\\/]/).filter(Boolean);
  for (let k = parts.length; k > 0; k--) {
    const lead = `${parts.slice(-k).join('/')}/`;
    const rest = path.slice(lead.length);
    if (path.startsWith(lead) && I.file.has(rest)) return rest;
  }
  return undefined;
}

function matchFile(I: QueryIndex, path: string, raw: string, anchor = '') {
  if (I.file.has(path)) return path;
  if (path.startsWith('/')) return I.byAbsolutePath().get(path);
  const rooted = underRoot(I, path);
  if (rooted) return rooted;
  const sameName =
    I.byBasename().get(path.slice(path.lastIndexOf('/') + 1)) ?? [];
  const hits = sameName.filter(id => id.endsWith(`/${path}`));
  if (hits.length <= 1) return hits[0];
  throw new QueryError(
    `${raw} is ambiguous: ${hits.length} files end with it`,
    {
      candidates: hits,
      arg: raw,
      anchor,
    }
  );
}

export interface Location {
  id: string;
  line?: number;
  column?: number;
}

/** Prefer literal paths, including names containing '#' or ':', before interpreting source anchors. */
export function resolveLocation(I: QueryIndex, arg: unknown): Location {
  const raw = textOf(arg).trim();
  if (!raw) throw new QueryError('missing file argument');
  let path = raw.replace(/^\.\//, '');
  if (I.root && path.startsWith(`${I.root}/`))
    path = path.slice(I.root.length + 1);
  let id = matchFile(I, path, raw);
  if (id) return { id };
  const anchor = /:(\d+)(?::(\d+))?$/.exec(path);
  if (anchor) {
    path = path.slice(0, anchor.index);
    id = matchFile(I, path, raw, anchor[0]);
    if (id) {
      const line = Number(anchor[1]);
      const column = anchor[2] ? Number(anchor[2]) : undefined;
      if (![line, column ?? 1].every(n => Number.isSafeInteger(n) && n > 0))
        throw new QueryError(`invalid source location in ${raw}`);
      return { id, line, ...(column && { column }) };
    }
  }
  if (path.includes('#')) {
    path = fileOf(path);
    id = matchFile(I, path, raw);
    if (id) return { id };
  }
  const lower = path.toLowerCase();
  const near = I.ids.filter(candidate =>
    candidate.toLowerCase().includes(lower)
  );
  throw new QueryError(
    `no file is ${raw}${near.length ? `; ${near.length} contain it` : ''}`,
    { candidates: near, arg: raw, anchor: anchor?.[0] }
  );
}

export const resolveFile = (I: QueryIndex, arg: unknown) =>
  resolveLocation(I, arg).id;

// The part of a symbol id after the file, without the overload suffix: `Functor.map` of `cats/Functor.scala#Functor.map@2`.
const qualifiedOf = (id: string) =>
  id.slice(id.indexOf('#') + 1).replace(/@\d+$/, '');
const isQualifiedSuffix = (id: string, name: string) => {
  const q = qualifiedOf(id);
  return q === name || q.endsWith(`.${name}`);
};

const HEADER = /\.(?:h|hh|hpp|hxx|h\+\+|cuh|inc)$/i;
const CALLABLE = new Set(['function', 'method']);

/**
 * The one definition a C or C++ prototype stands for: the declaration with a body (an end line) of the same
 * qualified name, when the prototype is a bodiless callable in a header and no other definition competes.
 */
function definitionOf(I: QueryIndex, id: string) {
  const { byId, byName } = I.symbols();
  const s = byId.get(id);
  if (!s || s.endLine != null || !CALLABLE.has(s.kind) || !HEADER.test(s.file))
    return undefined;
  const q = qualifiedOf(id);
  const defs = (byName.get(s.name) ?? []).filter(other => {
    const o = byId.get(other)!;
    return o.endLine != null && o.kind === s.kind && qualifiedOf(other) === q;
  });
  return defs.length === 1 ? defs[0] : undefined;
}

function redirectTo(id: string, to: string, arg: string) {
  return new QueryError(`${arg} is a prototype; its definition is ${to}`, {
    arg,
    redirect: { to, note: `${id} is a prototype: its definition is ${to}` },
  });
}

function symbolsInFile(I: QueryIndex, fileArg: string, name: string) {
  const file = resolveFile(I, fileArg);
  const { byId, byName } = I.symbols();
  if (byId.has(`${file}#${name}`)) return [`${file}#${name}`];
  // A partial qualifier (A.run in Outer.A.run) shares the indexed final name.
  const same = (byName.get(shortName(name)) ?? []).filter(id => {
    const s = byId.get(id)!;
    return (
      s.file === file &&
      (s.name === name ||
        s.name.endsWith(`.${name}`) ||
        isQualifiedSuffix(id, name))
    );
  });
  if (same.length) return same;
  // Scala and C# ids carry the type in the id, not in the symbol name.
  return [...byId.keys()].filter(
    id => byId.get(id)!.file === file && isQualifiedSuffix(id, name)
  );
}

/** A symbol argument (file#name with any file form, or a bare name) → its symbol id; ambiguity lists candidates. */
export function resolveSymbol(
  I: QueryIndex,
  arg: unknown,
  { definition = false }: { definition?: boolean } = {}
) {
  const raw = textOf(arg).trim();
  if (!raw) throw new QueryError('missing symbol argument');
  const { byId, byName } = I.symbols();
  if (byId.has(raw)) {
    const def = definition ? definitionOf(I, raw) : undefined;
    if (def) throw redirectTo(raw, def, raw);
    return raw;
  }
  const at = raw.indexOf('#');
  let hits =
    at > 0
      ? symbolsInFile(I, raw.slice(0, at), raw.slice(at + 1))
      : (byName.get(raw) ?? []);
  // `Type.member` names the member through its type: the symbol part of the id, not the bare member name.
  if (!hits.length && at < 0)
    hits = [...byId.keys()].filter(id => isQualifiedSuffix(id, raw));
  if (hits.length === 1) return hits[0];
  if (hits.length > 1) {
    const sorted = hits.toSorted(byText);
    // A prototype in a header and its definition are one function: answer with the definition.
    const bodies = sorted.filter(id => byId.get(id)!.endLine != null);
    if (
      bodies.length === 1 &&
      sorted.every(id => id === bodies[0] || definitionOf(I, id) === bodies[0])
    )
      throw redirectTo(
        sorted.find(id => id !== bodies[0])!,
        bodies[0],
        raw
      );
    const overloads = sorted.every(id => /@\d+$/.test(id));
    throw new QueryError(
      overloads && new Set(sorted.map(qualifiedOf)).size === 1
        ? `${raw} has ${hits.length} overloads (${sorted.map(id => id.slice(id.lastIndexOf('@'))).join(', ')}); name one`
        : `${raw} is ambiguous: ${hits.length} symbols match`,
      { candidates: sorted, arg: raw }
    );
  }
  const lower = raw.toLowerCase();
  const near = [...byId.keys()]
    .filter(id => id.toLowerCase().includes(lower))
    .toSorted(byText);
  throw new QueryError(
    `no symbol is ${raw}${near.length ? `; ${near.length} contain it` : ''}`,
    { candidates: near, arg: raw }
  );
}
