import {
  declarationEvidenceShape,
  disclosure,
  evidenceCollection,
  identity,
  PartialReasonSchema,
  recordKeys,
  SourceByteRangeSchema,
} from '@octocodeai/octocode-core/authoring-output';
import { z } from 'zod';
import { GraphSourceOriginSchema } from './sources.ts';

const rows = <T extends z.ZodType>(item: T) =>
  evidenceCollection(z.array(item));

const count = z.number().int().nonnegative();
const object = recordKeys(z.record(z.string(), z.unknown()));

/**
 * When an import takes effect, as the engine's edge-kind table decides it
 * (native `ast_graph/edges.rs` `Load`).
 */
export const GraphLoadSchema = z
  .enum(['eager', 'deferred', 'type', 'compile', 'data', 'unknown'])
  .describe(
    'When the import takes effect: eager while the importing module loads; deferred later, on a call (import(), a Python import in a function); type never (erased: import type, an elided import); compile at compile or link time (Rust, Go, Java, C includes); data embedded as bytes; unknown not established.'
  );

/** A declaration's signature text as written (no inference). */
const signatureShape = {
  params: z
    .string()
    .optional()
    .describe(
      "The declaration's parameter list as written, whitespace collapsed; absent when its grammar has none."
    ),
  returns: z
    .string()
    .optional()
    .describe(
      "The declaration's return type as written, whitespace collapsed; absent when none is written."
    ),
};
/**
 * A snapshot a graphQuery result names: its id, and its root only outside
 * the workspace. The result's `graph`, a drift's `baseline` and the
 * envelope's shared `graph` all name a snapshot this one way.
 */
export const GraphSnapshotSchema = z.strictObject({
  id: identity(z.string()),
  root: identity(z.string().optional()),
  createdAt: z.string().optional(),
  partialReasons: disclosure(z.array(PartialReasonSchema).optional()).describe(
    'Why every answer from this snapshot may miss rows (files its build skipped); absent when none.'
  ),
});

/**
 * A row value every listed row of a traversal, lookup or impact page may
 * share: graphQuery states it once on data and its rows omit it (witness
 * and unresolved rows always state their own edge and confidence).
 */
const sharedOnPage = (name: string) =>
  `A page whose rows all share one ${name} states it once on data: a row without ${name} has the page's.`;

/** How a symbol node's `id` names its file and its name. */
const NAMED_BY_ID =
  "Absent when id states it: a symbol's id is path#name (a member: path#Parent.name), so path is the id before # and symbolName the id's last name.";

export const GraphNodeEvidenceSchema = z
  .looseObject({
    ...declarationEvidenceShape,
    sourceOrigin: disclosure(GraphSourceOriginSchema.optional()),
    selectionOrigin: disclosure(GraphSourceOriginSchema.optional()),
    id: z.string().optional(),
    kind: z
      .string()
      .optional()
      .describe(
        `file, package or directory; a symbol states its declaration kind (function, class, ...). ${sharedOnPage('kind')}`
      ),
    symbolName: z.string().optional().describe(NAMED_BY_ID),
    language: z.string().optional().describe(sharedOnPage('language')),
    roles: z.array(z.string()).optional(),
    path: z
      .string()
      .optional()
      .describe(`A symbol's file, from the workspace root. ${NAMED_BY_ID}`),
    line: count.optional(),
    endLine: count.optional(),
    exported: z.boolean().optional(),
    test: z.boolean().optional(),
    ecosystem: z
      .string()
      .optional()
      .describe(
        "A package's registry (npm, cargo, pypi, …), or builtin: shipped with the language or system."
      ),
    parent: z.string().optional(),
    ...signatureShape,
    in: recordKeys(z.record(z.string(), count)).optional(),
    out: recordKeys(z.record(z.string(), count)).optional(),
    next: z.array(recordKeys(z.record(z.string(), z.unknown()))).optional(),
  })
  .meta({ id: 'OutputGraphNodeEvidence', title: 'GraphNodeEvidence' });

const GraphImport = z
  .strictObject({
    from: identity(z.string()),
    to: identity(z.string()),
    line: count.optional(),
  })
  .meta({ id: 'GraphImport' });

const GraphCycleHop = z
  .strictObject({ from: identity(z.string()), line: count.optional() })
  .meta({ id: 'GraphCycleHop' });

const GraphWitnessHop = z
  .union([
    GraphImport,
    z.strictObject({
      from: identity(z.string()),
      to: identity(z.string()),
      via: GraphImport,
    }),
  ])
  .meta({ id: 'GraphWitnessHop' });

const GraphFindingSite = z
  .union([
    z.strictObject({ path: identity(z.string()), line: count.optional() }),
    z.strictObject({
      from: identity(z.string()),
      to: identity(z.string()),
      line: count.nullable(),
    }),
    z.strictObject({ message: z.string(), lines: z.array(count).optional() }),
  ])
  .meta({ id: 'GraphFindingSite' });

const GraphMention = z
  .union([
    z.string(),
    z.strictObject({ path: identity(z.string()), line: count }),
    z.strictObject({
      id: count,
      sourceOrigin: disclosure(GraphSourceOriginSchema),
    }),
  ])
  .meta({ id: 'GraphMention' });
const sitesByName = () =>
  evidenceCollection(recordKeys(z.record(z.string(), rows(GraphMention))));

const findingEvidence = z.looseObject({
  members: rows(z.string()).optional(),
  witness: rows(GraphWitnessHop).optional(),
  suggestedCuts: rows(GraphImport).optional(),
  dirs: rows(z.string()).optional(),
  exports: rows(z.string()).optional(),
  sites: rows(GraphFindingSite).optional(),
  mentionedIn: z.union([rows(GraphMention), sitesByName()]).optional(),
  textMentions: sitesByName().optional(),
});

const GraphMapDeclaration = z
  .strictObject({
    symbolName: identity(z.string()),
    kind: z.string(),
    line: count,
    ...signatureShape,
    refs: count.optional(),
  })
  .meta({ id: 'GraphMapDeclaration' });

// Detectors have different evidence vocabularies. Keep the facts inside
// shared and evaluated open while checking the note that carries them.
const GraphNote = z
  .union([
    z.string(),
    z.strictObject({
      detector: z.string().optional(),
      detectors: z.array(z.string()).optional(),
      skipped: z.string().optional(),
      filter: z.string().optional(),
      explanation: z.string().optional(),
      shared: object.optional(),
      evaluated: object.optional(),
    }),
  ])
  .meta({ id: 'GraphNote' });

/**
 * One graphQuery `impact` row (native `store/impact/report.rs` `impact_row`):
 * an affected file, its hop distance from a change and the edge that
 * reached it.
 */
export const GraphImpactRowSchema = z
  .strictObject({
    id: z.string().describe('Affected file node ID.'),
    depth: count
      .optional()
      .describe(
        `Hops from a changed file; 0 is changed. ${sharedOnPage('depth')}`
      ),
    risk: z
      .enum(['changed', 'direct', 'likely', 'transitive', 'candidate'])
      .describe(
        'changed: depth 0; direct: 1 (depends on it directly: inspect first, not proof of breakage); likely: 2; transitive: 3+; candidate: an import-only importer no linked reference proves affected.'
      ),
    confidence: z
      .enum(['high', 'medium', 'low'])
      .optional()
      .describe(sharedOnPage('confidence')),
    packageDistance: count
      .optional()
      .describe('Package boundaries crossed; omitted within one package.'),
    from: identity(z.string().optional()).describe(
      "Node the change reached this file from. A page whose rows all share one from states it once on data and its rows omit it: a row without from has the page's."
    ),
    edgeLine: count
      .optional()
      .describe(
        'Source line of the dependency edge in the affected file, when the graph records a site.'
      ),
    edge: z
      .string()
      .optional()
      .describe(
        `The edge kind that reached it (imports, uses, calls, ...); absent on a changed file's row (risk changed) and on a row reached from a changed config manifest (config names it). ${sharedOnPage('edge')}`
      ),
    via: z
      .string()
      .optional()
      .describe(
        "The edge's detail, as every graphQuery row states it: an import kind (static-import, ...) or a call resolution (local, import, ...); absent when the edge names none."
      ),
    typesOnly: z
      .literal(true)
      .optional()
      .describe('Reached through type-only references alone.'),
    roles: z.array(z.string()).optional(),
    config: z
      .string()
      .optional()
      .describe('config:<manifest> the row was reached from, with via config.'),
  })
  .meta({
    id: 'OutputGraphImpactRow',
    title: 'GraphImpactRow',
    description:
      'Rows list proven reach before candidate rows, each by depth, then path.',
  });

export const GraphResultRowSchema = z
  .looseObject({
    ...declarationEvidenceShape,
    path: z.string().optional().describe(NAMED_BY_ID),
    symbolName: z.string().optional().describe(NAMED_BY_ID),
    kind: z.string().optional().describe(sharedOnPage('kind')),
    language: z.string().optional().describe(sharedOnPage('language')),
    depth: count
      .optional()
      .describe(
        `Hops from target; 1 is a direct edge. ${sharedOnPage('depth')}`
      ),
    via: z
      .string()
      .optional()
      .describe(
        'The detail of the edge that reached this row: an import kind (static-import, ...) or a call resolution (local, import, scip, ...).'
      ),
    column: z
      .number()
      .int()
      .min(1)
      .optional()
      .describe(
        "A site row: the site's 1-based column (UTF-16 units) on line; one line can hold several sites."
      ),
    endLine: count.optional(),
    endColumn: z
      .number()
      .int()
      .min(1)
      .optional()
      .describe(
        'A site row: 1-based, exclusive (UTF-16 units), on endLine when stated, else on line.'
      ),
    category: z
      .enum(['file', 'cycle', 'transition', 'relation'])
      .optional()
      .describe('drift: the structural change this row records.'),
    change: z
      .enum([
        'added',
        'removed',
        'changed',
        'resolved',
        'staticToDynamic',
        'dynamicToStatic',
      ])
      .optional(),
    from: identity(z.string().optional()).describe(
      "drift: the source of a changed relation or import transition. view modules: the importing or calling directory. callers, callees, walk: the node the row was reached from (the previous hop); a row reached from target omits it. A page whose rows all share one from states it once on data and its rows omit it: a row without from has the page's."
    ),
    direction: z
      .enum(['in', 'out'])
      .optional()
      .describe(
        "direction both: out, from has the edge to this row's node (a callee, an import); in, this node has it to from (a caller, an importer)."
      ),
    to: z
      .string()
      .optional()
      .describe(
        'drift: the target of a changed relation or import transition. view modules: the imported directory.'
      ),
    edge: z
      .string()
      .optional()
      .describe(
        `The edge kind that reached this row (drift: the added or removed relation kind). ${sharedOnPage('edge')}`
      ),
    siteCount: count
      .optional()
      .describe(
        "Connection strength: distinct production source occurrences behind the row's edge (hubs: summed over the counted edges)."
      ),
    pageRank: z
      .number()
      .optional()
      .describe(
        "hubs rankBy pageRank: the node's share of rank; all nodes sum to 1."
      ),
    commits: count
      .optional()
      .describe(
        'cochange: non-merge commits that changed both target and this file.'
      ),
    share: z
      .number()
      .optional()
      .describe("cochange: commits divided by the target's commits."),
    linked: z
      .boolean()
      .optional()
      .describe(
        'cochange: an edge of the snapshot joins this file and target, either way.'
      ),
    sourceRange: disclosure(SourceByteRangeSchema.nullable().optional()),
    sourceOrigin: disclosure(GraphSourceOriginSchema.nullable().optional()),
    selectionOrigin: disclosure(GraphSourceOriginSchema.optional()),
    nodes: rows(z.string()).optional(),
    witness: rows(GraphCycleHop)
      .optional()
      .describe(
        "cycles: one ring through the group, in order, as {from, line}: from imports the next entry's from (the last imports the first) at line, its line in from (absent when the snapshot recorded none)."
      ),
    files: rows(z.string()).optional(),
    candidates: rows(z.union([GraphNodeEvidenceSchema, z.string()])).optional(),
    declarations: rows(GraphMapDeclaration)
      .optional()
      .describe(
        "map: the file's declarations, most referenced first, as {symbolName, kind, line, params?, returns?, refs?}."
      ),
    evidence: z.union([z.string(), findingEvidence]).optional(),
    ...signatureShape,
    importKind: z
      .string()
      .optional()
      .describe(
        "diagnostics: an outside-root or unresolved-internal row of an import states the edge kind that import would link as, named as a linked import's detail."
      ),
    load: GraphLoadSchema.optional().describe(
      'diagnostics: with importKind, when that import takes effect.'
    ),
  })
  .meta({ id: 'OutputGraphResultRow', title: 'GraphResultRow' });

// Explicit config seeds have only path and scope. A revision comparison
// also reports whether this config seeded the walk and any keys it read.
const GraphConfigChange = z
  .strictObject({
    path: identity(z.string()),
    scope: identity(z.string()),
    seeded: z.boolean().optional(),
    keys: z.array(z.string()).optional(),
  })
  .meta({ id: 'GraphConfigChange' });

const GraphUnlinkedImport = z
  .strictObject({
    path: identity(z.string()),
    line: count,
    message: z.string(),
  })
  .meta({ id: 'GraphUnlinkedImport' });

export const GraphSummarySchema = z.looseObject({
  targetCommits: count
    .optional()
    .describe(
      'cochange: non-merge commits that changed target; share divides by it.'
    ),
  filesAdded: count
    .optional()
    .describe('drift: files absent from the baseline.'),
  filesRemoved: count
    .optional()
    .describe('drift: baseline files no longer present.'),
  filesChanged: count
    .optional()
    .describe('drift: files whose source digest changed.'),
  cyclesAdded: count
    .optional()
    .describe(
      'drift: cycle groups, as the cycles operation lists them (every file), absent from the baseline.'
    ),
  cyclesResolved: count
    .optional()
    .describe('drift: baseline cycle groups no longer present.'),
  staticToDynamic: count
    .optional()
    .describe('drift: static imports that became dynamic.'),
  dynamicToStatic: count
    .optional()
    .describe('drift: dynamic imports that became static.'),
  relationsAdded: count
    .optional()
    .describe('drift: relations absent from the baseline.'),
  relationsRemoved: count
    .optional()
    .describe('drift: baseline relations no longer present.'),
  nodes: z
    .number()
    .int()
    .optional()
    .describe('drift: signed node-count change, current minus baseline.'),
  edges: z
    .number()
    .int()
    .optional()
    .describe('drift: signed edge-count change, current minus baseline.'),
  changed: evidenceCollection(z.array(z.string()))
    .optional()
    .describe(
      'impact: changed symbols and packages; a changed file is its depth-0 row (risk changed), not repeated here.'
    ),
  configChanges: evidenceCollection(z.array(GraphConfigChange))
    .optional()
    .describe(
      'impact: changed config files, each {path, scope, seeded, keys}: its scope, whether it seeded the walk, and the changed keys.'
    ),
  affectedEntrypoints: count
    .optional()
    .describe(
      'impact: entrypoint files among the rows; next.affectedEntrypoints lists them.'
    ),
  testsToRun: count
    .optional()
    .describe(
      'impact: test files the change reaches at any depth, past maxDepth included; a file under a test directory that test files import, whose own name marks no test, is support code and not counted. next.testsToRun lists them as {path, functions}: functions names the test functions reached in that file; a row without functions declares tests none of which is reached (the file is reached only through imports or contains) or declares none: run the whole file.'
    ),
  testFunctions: count
    .optional()
    .describe(
      'impact: test functions reached; next.testsToRun lists them by file.'
    ),
  components: evidenceCollection(z.array(z.string())).optional(),
  unmapped: count
    .optional()
    .describe(
      'impact since: changed paths outside the graph (its own snapshot files left out); next.unmapped lists them as {path, status: added|deleted|modified}.'
    ),
  notes: rows(GraphNote)
    .optional()
    .describe(
      "issues: an entry {detector, shared} holds the fields every row of a detector listing two or more rows states alike, taken off those rows (an evidence key under evidence): a row without such a field has its detector's; shared.controls are those every row applied, and a row's own controls add to them."
    ),
  unlinkedPathImports: evidenceCollection(z.array(GraphUnlinkedImport))
    .optional()
    .describe(
      'dependents: path imports that name the target but link no edge (path, line, message).'
    ),
  precision: z
    .enum(['symbol', 'file'])
    .optional()
    .describe(
      'impact: symbol when a symbol is changed and no config file is: importers whose linked references name only other items are skipped, and import-only importers (namespace, glob, unlinked) are listed as risk candidate and not expanded; file otherwise. One import that links several files of one directory (a Go package, a Java package glob) binds when the importer links any name of that package. Candidate rows are file-level: no linked reference proves them.'
    ),
  allAffected: z
    .boolean()
    .optional()
    .describe(
      'impact: a root-scope config file changed, so every snapshot file is seeded as changed.'
    ),
  byDepth: recordKeys(z.record(z.string(), count))
    .optional()
    .describe('impact: affected files per hop from a change; 0 is changed.'),
  depthLimited: z
    .boolean()
    .optional()
    .describe(
      'impact: maxDepth left affected files unlisted; a warning counts them and related repeats the call at the depth that lists every one. testsToRun and testFunctions still count every test reached.'
    ),
  maxDepth: count.optional().describe('impact: hop bound this walk used.'),
  since: z
    .string()
    .optional()
    .describe('impact: the revision of an empty since walk.'),
  reason: z
    .string()
    .optional()
    .describe('impact: why a since walk has no changed graph file.'),
  byDetector: recordKeys(z.record(z.string(), count))
    .optional()
    .describe('issues: findings per detector before tiering.'),
  entrypoints: object
    .optional()
    .describe(
      'issues: entrypoints the detectors used and the rules that found them.'
    ),
  fileRoles: recordKeys(z.record(z.string(), count))
    .optional()
    .describe('issues: files per inferred role.'),
  health: object
    .optional()
    .describe(
      'issues: whole-snapshot structure measures (cycles, coupling, reach).'
    ),
  method: z
    .string()
    .optional()
    .describe(
      "issues: how findings are ranked. score = severity × confidence × (0.5 + 0.5 × rank), ×1.1 (at most 1) per other detector flagging the subject; rank is the highest PageRank percentile among the subject's files (not the impact operation)."
    ),
  minTier: count.optional().describe('issues: lowest tier shown.'),
  hiddenBelowTier: count
    .optional()
    .describe(
      'issues: findings left out by minTier or minScore; byDetector counts before this filter, so its sum is pagination.total plus hiddenBelowTier.'
    ),
});

const GraphResolvedFinding = z
  .strictObject({
    id: identity(z.string()),
    detector: z.string().optional(),
    subject: z.string().optional(),
    title: z.string().optional(),
  })
  .meta({ id: 'GraphResolvedFinding' });

const GraphIssuesBaselineSchema = z.strictObject({
  graph: z.string().optional().describe('issues: the baseline snapshot ID.'),
  new: count.optional().describe('issues: findings absent from the baseline.'),
  existing: count
    .optional()
    .describe('issues: findings the baseline also has.'),
  resolved: count
    .optional()
    .describe('issues: baseline findings this snapshot no longer has.'),
  resolvedFindings: evidenceCollection(
    z.array(GraphResolvedFinding)
  ).optional(),
});

export const GraphBaselineSchema = z.union([
  GraphSnapshotSchema,
  GraphIssuesBaselineSchema,
]);
