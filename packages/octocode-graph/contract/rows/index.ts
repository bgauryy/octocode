import {
  dataSchema,
  disclosure,
  evidenceCollection,
  identity,
  recordKeys,
  RelatedCallSchema,
  SkippedPathsSchema,
  SourceEvidenceSchema,
} from '@octocodeai/octocode-core/authoring-output';
import { z } from 'zod';
import { graphConfidence } from '../fields.ts';
import { ArgumentCoverageSchema } from './arguments.ts';
import {
  GraphBaselineSchema,
  GraphNodeEvidenceSchema,
  GraphImpactRowSchema,
  GraphResultRowSchema,
  GraphSummarySchema,
  GraphSnapshotSchema,
} from './collections.ts';
import {
  GraphEvidenceResultsSchema,
  GraphCoverageSchema,
  GraphExtractionSchema,
  GraphLinkageSchema,
} from './evidence.ts';

const object = recordKeys(z.record(z.string(), z.unknown()));
const count = z.number().int().nonnegative();

// The origin has no incoming edge. Later nodes carry the evidence
// recorded at the site where the preceding node reaches them.
// relation_json omits signatures. Parent, degrees and follow-ups belong
// to node answers, never to a path hop, even on a continuation page.
const GraphPathHop = z
  .strictObject({
    ...GraphNodeEvidenceSchema.omit({
      next: true,
      parent: true,
      in: true,
      out: true,
      params: true,
      returns: true,
    }).shape,
    edge: z.string().optional(),
    via: z.string().optional(),
    edgeLine: count.optional(),
    confidence: graphConfidence.optional(),
  })
  .meta({ id: 'GraphPathHop' });

// Earlier snapshots can omit linking. Current writers always record it.
const GraphLanguageStat = z
  .strictObject({
    language: identity(z.string()),
    files: count,
    linking: z.string().optional(),
  })
  .meta({ id: 'GraphLanguageStat' });

export const GraphFreshnessSchema = z.strictObject({
  fresh: z.boolean(),
  analysisCurrent: z.boolean(),
});

/**
 * A fact of the snapshot a graphQuery result read, which a batch states once
 * per snapshot (`pageContextFields.batchStatedOnce`).
 */
const SNAPSHOT_FACT =
  'A later result of a batch that reads the same snapshot omits it when equal to the one last stated for that snapshot; absent there on an operation that reports it, it is that one.';

/** A row value every listed row shares, stated once by graphQuery itself. */
const onceOnData = (name: string) =>
  `The ${name} every listed row shares, stated once: a row without ${name} has this one.`;

export const GRAPH_TOOL_DATA_SCHEMAS = {
  graphBuild: dataSchema(
    'graphBuild',
    {
      graph: identity(z.string().optional()).describe(
        'Published snapshot ID. Use this string as graphQuery.graph to read the same build.'
      ),
      root: identity(z.string().optional()).describe(
        "The scanned root, workspace-relative inside the workspace; absent when it is the request's path as sent."
      ),
      counts: object.optional(),
      linkage: GraphLinkageSchema.optional(),
      scan: object.optional(),
      calls: object.optional(),
      diagnostics: object.optional(),
      skippedPaths: disclosure(SkippedPathsSchema.optional()),
      pruned: evidenceCollection(z.array(z.string()))
        .optional()
        .describe(
          "IDs of the snapshots this build's retention removed; warnings state why, with counts."
        ),
      unfinishedJobBytes: count
        .optional()
        .describe(
          'Bytes of unfinished extraction jobs of other scopes kept under the graph home for their resume; omitted when none. Publication removes a job whose root is gone, that a later snapshot of its root superseded, or that an older version wrote.'
        ),
      progress: z
        .strictObject({ committedFiles: count, remainingFiles: count })
        .optional()
        .describe(
          "A paused build's extraction: files committed so far and files left."
        ),
      scip: z
        .enum(['indexed', 'failed'])
        .optional()
        .describe(
          "Rust call targets from a rust-analyzer SCIP index, which runs only because the user's own rust-analyzer settings enable both cargo.buildScripts.enable and procMacro.enable (the index runs the repository's build scripts and proc macros). indexed: the calls it resolved carry resolution scip (graphQuery rows and witnesses: via scip); failed: this snapshot holds syntax edges only, a warning names why, and the next build retries. Absent: the tier is off."
        ),
      reused: z
        .literal(true)
        .optional()
        .describe(
          'The scope was unchanged since this snapshot was built, so it was returned without a rebuild; refresh rebuilds it.'
        ),
    },
    ['graph', 'error', 'progress']
  ),
  graphQuery: dataSchema(
    'graphQuery',
    {
      sourceEvidence: disclosure(SourceEvidenceSchema.optional()),
      graph: GraphSnapshotSchema.optional().describe(
        'The snapshot this result read, named by id. root: stated only for a snapshot outside the workspace, the absolute root every path and file key of this result is named from (root + "/" + key names the file); inside the workspace paths are workspace-relative and graphBuild states the root.'
      ),
      operation: z.string().optional(),
      rows: evidenceCollection(
        z.array(
          z.union([GraphImpactRowSchema, GraphResultRowSchema, z.string()])
        )
      ).optional(),
      freshness: GraphFreshnessSchema.optional().describe(
        `Present only when the snapshot is stale or its analysis is not current; absent when it is fresh and current. ${SNAPSHOT_FACT}`
      ),
      coverage: GraphCoverageSchema.optional().describe(SNAPSHOT_FACT),
      argumentCoverage: ArgumentCoverageSchema.optional().describe(
        `${ArgumentCoverageSchema.description} ${SNAPSHOT_FACT}`
      ),
      linkage: GraphLinkageSchema.optional(),
      linkageByLanguage: recordKeys(
        z.record(z.string(), GraphLinkageSchema)
      ).optional(),
      extraction: GraphExtractionSchema.optional(),
      counts: object.optional(),
      scan: object.optional(),
      imports: object.optional(),
      calls: object.optional(),
      diagnostics: z
        .strictObject({
          total: count,
          byCode: recordKeys(z.record(z.string(), count)).optional(),
        })
        .optional(),
      octocodeVersion: z.string().optional(),
      languages: evidenceCollection(z.array(GraphLanguageStat)).optional(),
      callConfidence: graphConfidence.optional(),
      confidence: identity(graphConfidence.optional()).describe(
        'The weakest confidence of the name-bound edges the request counted, or the confidence every listed row shares, stated once: a row without confidence has this one.'
      ),
      kind: identity(z.string().optional()).describe(onceOnData('kind')),
      edge: identity(z.string().optional()).describe(onceOnData('edge')),
      depth: identity(count.optional()).describe(onceOnData('depth')),
      language: identity(z.string().optional()).describe(
        onceOnData('language')
      ),
      testEdges: z
        .string()
        .optional()
        .describe(
          'excluded: the counts and rankings of this result leave test edges out.'
        ),
      from: identity(z.string().optional()).describe(
        'The from every listed row shares, stated once; a row without from has this one. path: the start node.'
      ),
      to: identity(z.string().optional()).describe(
        'path with found false: the end node the walk never reached.'
      ),
      node: GraphNodeEvidenceSchema.optional(),
      target: GraphNodeEvidenceSchema.optional(),
      edges: z
        .array(z.string())
        .optional()
        .describe(
          "The edge kinds the request chose; absent when they are the operation's default."
        ),
      summary: GraphSummarySchema.optional(),
      baseline: GraphBaselineSchema.optional(),
      rankBy: z
        .string()
        .optional()
        .describe(
          'What hubs rows rank by, stated when the request chose a ranking (rankBy, direction, edges or confidence), e.g. "pageRank of imports weighted by sites": degree prints fanIn (fanOut with direction out) of the counted edge kinds; pageRank prints pageRank of them (reversed with direction out) weighted by sites; with calls, "(confidence <level>)" names the weakest call confidence counted. Absent: the request chose none of them, so rows rank by fanIn of imports (kind symbol: fanIn of calls (confidence high)). map rows always rank by pageRank of production imports, calls, uses and inherits between files, weighted by sites; an import cycle ranks as one node, split by its files\' pageRank.'
        ),
      found: z.boolean().optional(),
      around: evidenceCollection(z.array(z.string()))
        .optional()
        .describe(
          'map: resolved file IDs used to focus the ranking, on the first page when a target resolves.'
        ),
      hops: evidenceCollection(z.array(GraphPathHop))
        .optional()
        .describe(
          'Nodes in path order, starting at target. Each later node names its incoming edge, with via, edgeLine and confidence when known. Distance is the number of nodes minus one.'
        ),
      interpretation: z
        .strictObject({
          kind: z.literal('candidate'),
          conditionCompatibility: z.literal('notAssessed'),
          execution: z.literal('notObserved'),
        })
        .optional(),
      checked: count.optional(),
      fresh: z.boolean().optional(),
      analysisCurrent: z.boolean().optional(),
      reingest: RelatedCallSchema.optional(),
      list: z.string().optional(),
      cycle: z.string().optional(),
      candidates: evidenceCollection(
        z.array(z.union([GraphNodeEvidenceSchema, z.string()]))
      ).optional(),
      related: z
        .array(RelatedCallSchema)
        .optional()
        .describe(
          "For an ambiguous reference: one call per listed candidate, the same request naming that candidate's id."
        ),
    },
    ['graph', 'error']
  ).and(GraphEvidenceResultsSchema),
};
