// Saved evidence comparison. Locations are witnesses, not relation identity: inserting a line must not
// remove/re-add a declaration or call. Preserve the complete original rows whenever their semantics change.
import { fileOf } from '../ids.ts';
import { sha256 } from './paging/hash.ts';
import type { QueryData } from './query-index.ts';
import type { CallEdge, Declaration, GraphEdge, ImportEdge } from './types.ts';

export interface Changed<T> {
  before: T;
  after: T;
  fields: string[];
  /** A missing value can mean absent syntax or an older export that did not record the field. */
  uncertainFields?: string[];
}

export interface EvidenceChanges<T> {
  added: T[];
  removed: T[];
  changed: Changed<T>[];
}

// Object insertion order does not change saved evidence identity; array order remains evidence.
function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === 'object')
    return Object.fromEntries(
      Object.entries(value)
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([key, item]) => [key, canonical(item)])
    );
  return value;
}
const identity = (value: unknown) => JSON.stringify(canonical(value));

export function changedFields(
  before: Record<string, unknown>,
  after: Record<string, unknown>
) {
  return [...new Set([...Object.keys(before), ...Object.keys(after)])]
    .sort()
    .filter(key => identity(before[key]) !== identity(after[key]));
}

function compare<T>(
  before: T[],
  after: T[],
  keyBefore: (row: T) => string,
  keyAfter: (row: T) => string,
  semantic: (row: T) => Record<string, unknown>
): EvidenceChanges<T> {
  const old = Map.groupBy(before, keyBefore),
    next = Map.groupBy(after, keyAfter);
  const added: T[] = [],
    removed: T[] = [],
    changed: Changed<T>[] = [];
  for (const key of [...new Set([...old.keys(), ...next.keys()])].sort()) {
    const was = old.get(key) ?? [],
      now = next.get(key) ?? [];
    if (!was.length) added.push(...now);
    else if (!now.length) removed.push(...was);
    else if (was.length === 1 && now.length === 1) {
      const beforeFields = semantic(was[0]),
        afterFields = semantic(now[0]);
      const fields = changedFields(beforeFields, afterFields);
      const uncertainFields = fields.filter(
        field =>
          beforeFields[field] === undefined || afterFields[field] === undefined
      );
      if (fields.length)
        changed.push({
          before: was[0],
          after: now[0],
          fields,
          ...(uncertainFields.length && { uncertainFields }),
        });
    } else if (identity(was.map(semantic)) !== identity(now.map(semantic))) {
      // Duplicate saved keys cannot prove pairing. Keep every row as removed/added instead of picking one.
      removed.push(...was);
      added.push(...now);
    }
  }
  return { added, removed, changed };
}

function renamedSymbol(id: string, name: (path: string) => string) {
  const separator = id.indexOf('#');
  return separator < 0
    ? name(id)
    : name(id.slice(0, separator)) + id.slice(separator);
}

const relationKey = (edge: GraphEdge, name: (path: string) => string) =>
  `${renamedSymbol(edge.source, name)}\0${renamedSymbol(edge.target, name)}`;
export const declarationsOf = (D: QueryData) =>
  (D as QueryData & { declarations?: Declaration[] }).declarations;
const declarationPair = (
  before: QueryData,
  after: QueryData
): [Declaration[] | undefined, Declaration[] | undefined] => {
  // Both sides must describe the same family; all declarations and call-graph symbols are not equivalent.
  if (
    Array.isArray(declarationsOf(before)) &&
    Array.isArray(declarationsOf(after))
  )
    return [declarationsOf(before), declarationsOf(after)];
  return [before.symbols, after.symbols];
};

export function comparisonAvailability(
  before: QueryData,
  after: QueryData
): Record<string, boolean> {
  const both = (check: (D: QueryData) => boolean) =>
    check(before) && check(after);
  const files = both(D => Array.isArray(D.files));
  const edges = both(D => Array.isArray(D.fileEdges));
  const declarations = declarationPair(before, after).every(Array.isArray);
  return {
    files,
    edges,
    declarations,
    calls: both(D => Array.isArray(D.calls)),
    imports: both(D => Array.isArray(D.imports)),
    cycles: both(D => Array.isArray(D.metrics?.cycles)),
    'packages.links':
      files &&
      edges &&
      both(D => D.files!.every(f => typeof f.chunk === 'string')),
    'packages.coupling': both(D => Array.isArray(D.metrics?.packages)),
    reach: files && edges,
    'ranks.pagerank':
      files &&
      both(D => D.files!.every(f => typeof f.metrics?.pagerank === 'number')),
    'ranks.betweenness':
      files &&
      both(D =>
        D.files!.every(f => typeof f.metrics?.betweenness === 'number')
      ),
    'links.broken': both(
      D => Array.isArray(D.links) && Array.isArray(D.unresolvedLinks)
    ),
    'links.stale': both(D => Array.isArray(D.links)),
  };
}

function unavailableFields(before: QueryData, after: QueryData): string[] {
  const out: string[] = [];
  const [old, next] = declarationPair(before, after);
  const groups: [
    string,
    readonly object[] | undefined,
    readonly object[] | undefined,
    string[],
  ][] = [
    [
      'declarations',
      old,
      next,
      ['name', 'kind', 'exported', 'params', 'returns'],
    ],
    [
      'calls',
      before.calls,
      after.calls,
      ['count', 'confidence', 'resolution', 'via'],
    ],
    [
      'imports',
      before.imports,
      after.imports,
      ['count', 'confidence', 'resolution', 'kindLines', 'loads'],
    ],
    [
      'edges',
      before.fileEdges,
      after.fileEdges,
      ['weight', 'imports', 'calls', 'strong', 'load'],
    ],
  ];
  for (const [group, a, b, fields] of groups)
    if (a && b)
      for (const field of fields)
        if (
          [...a, ...b].some(
            row => (row as Record<string, unknown>)[field] === undefined
          )
        )
          out.push(`${group}.${field}`);
  if (Boolean(declarationsOf(before)) !== Boolean(declarationsOf(after)))
    out.push('declarations.complete-family');
  return out;
}

export function declarationChanges(
  before: QueryData,
  after: QueryData,
  name: (path: string) => string
) {
  const [old, next] = declarationPair(before, after);
  if (!old || !next)
    return {
      added: [],
      removed: [],
      changed: [],
    } as EvidenceChanges<Declaration>;
  return compare<Declaration>(
    old,
    next,
    row => renamedSymbol(row.id, name),
    row => row.id,
    row => ({
      name: row.name,
      kind: row.kind,
      exported: row.exported,
      params: row.params,
      returns: row.returns,
    })
  );
}

const edgeSemantics = (row: GraphEdge): Record<string, unknown> => ({
  count: row.count,
  confidence: row.confidence,
  resolution: row.resolution?.toSorted(),
  test: Boolean(row.test),
  // Preserve kind occurrence changes while ignoring line relocation within each kind.
  kinds:
    row.kindLines &&
    Object.fromEntries(
      Object.entries(row.kindLines).map(([kind, lines]) => [kind, lines.length])
    ),
  loads: row.loads,
});

export function callChanges(
  before: QueryData,
  after: QueryData,
  name: (path: string) => string
) {
  const result =
    before.calls && after.calls
      ? compare<CallEdge>(
          before.calls.filter(row => !row.test),
          after.calls.filter(row => !row.test),
          row => relationKey(row, name),
          row => relationKey(row, path => path),
          row => ({ ...edgeSemantics(row), via: row.via })
        )
      : { added: [], removed: [], changed: [] };
  return {
    added: result.added.length,
    removed: result.removed.length,
    addedEdges: result.added,
    removedEdges: result.removed,
    changedEdges: result.changed,
  };
}

export function importChanges(
  before: QueryData,
  after: QueryData,
  name: (path: string) => string
): EvidenceChanges<ImportEdge> {
  if (!before.imports || !after.imports)
    return { added: [], removed: [], changed: [] };
  return compare(
    before.imports.filter(row => !row.test),
    after.imports.filter(row => !row.test),
    row => relationKey(row, name),
    row => relationKey(row, path => path),
    edgeSemantics
  );
}

function coverage(D: QueryData) {
  return {
    ...(D.coverage && { coverage: D.coverage }),
    ...(D.callStats && { callStats: D.callStats }),
    uncoveredFiles: D.uncoveredFiles ?? [],
    fields: Object.fromEntries(
      ['files', 'imports', 'calls', 'symbols', 'declarations', 'fileEdges'].map(
        field => [field, Array.isArray((D as Record<string, unknown>)[field])]
      )
    ),
  };
}

// Different selections can only establish changes inside their intersection.
// Keep the original graph digests and report which evidence could be compared.
function inside(path: string, scopes: Set<string>) {
  for (let i = path.indexOf('/'); i >= 0; i = path.indexOf('/', i + 1))
    if (scopes.has(path.slice(0, i))) return true;
  return false;
}

function restrict(
  D: QueryData,
  scopes: Set<string>
): QueryData & { declarations?: Declaration[] } {
  const local = (edge: { source: string; target: string }) =>
    inside(fileOf(edge.source), scopes) && inside(fileOf(edge.target), scopes);
  const declared = (d: Declaration) => inside(d.file ?? fileOf(d.id), scopes);
  // Global rankings, package boundaries, cycles and links describe different universes.
  return {
    files: D.files
      ?.filter(f => inside(f.id, scopes))
      .map(({ metrics: _metrics, chunk: _chunk, ...f }) => f),
    declarations: declarationsOf(D)?.filter(declared),
    // Call-graph symbols can appear solely because a new scope adds a caller or
    // callee. Compare declarations only when both exports retain that full family.
    calls: D.calls?.filter(local),
    imports: D.imports?.filter(local),
    fileEdges: D.fileEdges?.filter(local),
  };
}

export function comparisonScope(before: QueryData, after: QueryData) {
  const a = before.coverage?.scopes,
    b = after.coverage?.scopes;
  if (!a && !b) return { before, after };
  const left = new Set(a),
    right = new Set(b);
  if (a && b && left.size === right.size && a.every(path => right.has(path)))
    return { before, after };
  const common = new Set(
    [...(a ?? []), ...(b ?? [])].filter(
      path =>
        (!a || left.has(path) || inside(path, left)) &&
        (!b || right.has(path) || inside(path, right))
    )
  );
  if (!common.size)
    throw new Error(
      'No shared scope. Compare builds with overlapping repository-relative directories.'
    );
  return {
    before: restrict(before, common),
    after: restrict(after, common),
    commonScopes: [...common].sort(),
  };
}

export function snapshotEvidence(
  originalBefore: QueryData,
  originalAfter: QueryData,
  { before, after, commonScopes }: ReturnType<typeof comparisonScope>,
  available: ReturnType<typeof comparisonAvailability>
) {
  const scopeWarning = commonScopes
    ? 'Compared only the shared scope. Changes outside it and whole-graph metrics are excluded.'
    : originalBefore.coverage?.isPartial || originalAfter.coverage?.isPartial
      ? 'Partial graph coverage. Missing evidence cannot establish absence.'
      : undefined;
  const snapshot = (D: QueryData) => ({
    contentSha256: sha256(identity(D)),
    root: D.section ?? null,
    ...(D.snapshot &&
      (D.snapshot.id === 'whole'
        ? { stitchedSnapshot: D.snapshot }
        : { nativeSnapshot: D.snapshot })),
  });
  const left = snapshot(originalBefore);
  return {
    snapshots: {
      before: left,
      after: originalBefore === originalAfter ? left : snapshot(originalAfter),
    },
    coverage: {
      declarationPopulation:
        declarationsOf(before) && declarationsOf(after)
          ? 'declarations'
          : available.declarations
            ? 'callGraphMembership'
            : 'unavailable',
      before: coverage(originalBefore),
      after: coverage(originalAfter),
      ...(commonScopes && { commonScopes }),
      ...(scopeWarning && { scopeWarning }),
      unavailableComparisons: Object.entries(available)
        .filter(([, supported]) => !supported)
        .map(([group]) => group),
      uncertainFields: unavailableFields(before, after),
      limitations: [
        'Saved graphs do not retain source content digests: body-only changes are not established by this comparison. Native graphQuery drift compares retained native snapshot file digests.',
        'File renames are bijective path/name heuristics, not proven content identity; matched relations are compared under those inferred names.',
        'Only evidence families present in both snapshots are compared. Missing collections are unknown, not empty; unavailableComparisons names skipped groups. Optional field changes remain observed evidence changes, with uncertainFields when an omitted value might mean either absent syntax or an older export that did not record it.',
        'Symbol identity uses root-relative saved keys. Repeated-name ordinals can change after inserting or removing same-named declarations; duplicate keys cannot establish correspondence.',
        'Calls and dependencies compare production relations. Location-only changes are not semantic changes; changed relations retain all before/after witnesses.',
      ],
    },
  };
}
