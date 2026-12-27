import {
  disclosure,
  identity,
  ParseAssessmentSchema,
  SourceByteRangeSchema,
} from '@octocodeai/octocode-core/authoring-output';
import { z } from 'zod';
import {
  graphConfidence,
  graphEdge,
  graphUnresolvedReason,
} from '../fields.ts';
import { GraphSourceOriginSchema } from './sources.ts';
import {
  argumentReferenceEvidenceShape,
  unsupportedArgumentGroupShape,
  unsupportedArgumentSlotShape,
} from './arguments.ts';
import { GraphLoadSchema } from './collections.ts';

const count = z.number().int().nonnegative();
const text = z.string().min(1);
/**
 * A page whose rows all state one `from` states it once on `data`
 * and its rows omit it (its tool's `hoistPlan.holder`); a row that states
 * its own value keeps it.
 */
const onceOnPage = (name: string) =>
  `A page whose rows all share one ${name} states it once on data and its rows omit it: a row without ${name} has the page's.`;

const site = {
  id: text
    .optional()
    .describe(
      'SHA-256 identity of the occurrence; returned with includeProvenance:true only.'
    ),
  from: identity(text.optional()).describe(
    `The site starts at this node. ${onceOnPage('from')}`
  ),
  path: text
    .optional()
    .describe(
      "The file holding the site; a row whose from (its own or the page's) is that file omits it."
    ),
  line: z.number().int().min(1),
  sourceDigest: disclosure(
    text.describe(
      'SHA-256 of decoded UTF-8 parser input, matching sourceRange; not the raw file digest. Absent with every span, origin and occurrence id on a file a read hid a value of at build.'
    )
  ),
  sourceRange: disclosure(
    SourceByteRangeSchema.nullable().describe(
      "UTF-8 span in sourceOrigin's unit; null with sourceOrigin when the projection has no observed span."
    )
  ),
  sourceOrigin: disclosure(GraphSourceOriginSchema.nullable()),
  derivation: z
    .strictObject({
      rule: text.describe(
        'The resolution or projection rule used to derive this observation.'
      ),
      version: text.describe(
        "Analysis and fact-format versions defining the rule's meaning."
      ),
    })
    .optional()
    .describe('Returned with includeProvenance:true.'),
  evidence: z
    .literal('syntax')
    .optional()
    .describe('Always syntax, as coverage.basis states; absent: syntax.'),
};

const witness = {
  ...site,
  line: z
    .number()
    .int()
    .min(1)
    .nullable()
    .describe(
      'Source line; null when a derived projection has no exact source occurrence.'
    ),
  to: text,
  via: z
    .string()
    .describe(
      "The edge's detail, as traversal rows name it: an import kind (static-import, ...) or a call resolution (local, import, receiver-type, scip, ...)."
    ),
  confidence: graphConfidence,
  test: z
    .boolean()
    .optional()
    .describe('The edge sits in test code; absent means false.'),
};

/**
 * A default row (includeProvenance:false) whose origins are all the file's own
 * text: `path`, `line` and `column` place it (one line can hold several
 * sites), so its spans, digest and occurrence identities return only
 * with includeProvenance:true. A parse that was not
 * clean stays because it qualifies the row.
 */
function leanRow(shape: z.ZodRawShape) {
  const {
    sourceDigest: _digest,
    sourceRange: _range,
    sourceOrigin: _origin,
    selectionByteRange: _selection,
    selectionOrigin: _selectionOrigin,
    bindingSourceRange: _binding,
    bindingOrigin: _bindingOrigin,
    recipient: _recipient,
    parseAssessment: _assessment,
    ...kept
  } = shape;
  return z.strictObject({
    ...kept,
    column: z
      .number()
      .int()
      .min(1)
      .optional()
      .describe(
        "The site's 1-based column (UTF-16 units) on line: one line can hold several sites. Absent when the file no longer holds the snapshot's text or a read hid a value in it; sourceRange then states the snapshot's UTF-8 span."
      ),
    endLine: z
      .number()
      .int()
      .min(1)
      .optional()
      .describe("The site's last line, when it is not line."),
    endColumn: z
      .number()
      .int()
      .min(1)
      .optional()
      .describe('1-based, exclusive (UTF-16 units), on endLine, else on line.'),
    sourceRange: SourceByteRangeSchema.optional().describe(
      "Stated in place of column when the file no longer holds the snapshot's text or a read hid a value in it: the site's UTF-8 span in it."
    ),
    parseAssessment: ParseAssessmentSchema.optional(),
  });
}

/** A row with its provenance beside the lean row of the same fields. */
function withLean(shape: z.ZodRawShape) {
  return [z.strictObject(shape), leanRow(shape)] as const;
}

function sourceProjection(shape: z.ZodRawShape) {
  return z.union([
    z.strictObject({
      ...shape,
      sourceRange: SourceByteRangeSchema,
      sourceOrigin: GraphSourceOriginSchema,
    }),
    z.strictObject({
      ...shape,
      sourceRange: disclosure(z.null()),
      sourceOrigin: disclosure(z.null()),
    }),
    leanRow(shape),
  ]);
}

const GraphWitnessSchema = z.union([
  sourceProjection({
    ...witness,
    edge: graphEdge.exclude(['passes']),
    importKind: z
      .string()
      .optional()
      .describe(
        "For an import of a package (to pkg:), the import's kind, named as a file import's via (static-import, type-import, dynamic-import, ...); via holds how the package is declared."
      ),
    load: GraphLoadSchema.optional().describe(
      'An imports witness: when the import takes effect, from its kind.'
    ),
  }),
  ...withLean({
    ...witness,
    ...argumentReferenceEvidenceShape,
    line: site.line,
    edge: z.literal('passes'),
  }),
]);

const bindingReason = graphUnresolvedReason.extract([
  'external-package',
  'not-declared-in-repo',
  'type-qualified-unmatched',
  'member-unknown-receiver-in-repo',
  'ambiguous',
  'arity-mismatch',
  'other',
]);
const unresolvedCall = sourceProjection({
  ...site,
  targetName: text,
  receiverType: text
    .optional()
    .describe(
      "The receiver's type path as the source spells it, when the call is on a typed receiver (a parameter typed `&engine::Client` gives `engine::Client`); never a resolved identity."
    ),
  edge: z.literal('calls'),
  reason: z.enum([
    ...bindingReason.options,
    'local-binding',
    'recovered-declaration',
  ]),
  candidates: z.array(text).optional(),
});
const unresolvedConstructor = sourceProjection({
  ...site,
  targetName: text.describe(
    'Observed construction type or keyword; not a resolved target identity.'
  ),
  edge: z.literal('calls'),
  reason: graphUnresolvedReason
    .extract([
      'constructor-target-unavailable',
      'constructor-binding-not-assessed',
      'unsupported-constructor-form',
    ])
    .describe(
      'Observed construction with unavailable target type, unassessed scope or delegation binding, or unsupported form. Each blocks name lookup and candidate identities.'
    ),
});
const passingReference = {
  ...site,
  ...argumentReferenceEvidenceShape,
  edge: z.literal('passes'),
};
const bindingSourceRange = SourceByteRangeSchema.describe(
  "Observed local or parameter binding that blocks name fallback, in bindingOrigin's unit representation."
);

export const GraphUnresolvedSiteSchema = z.union([
  unresolvedCall,
  unresolvedConstructor,
  ...withLean({
    ...passingReference,
    reason: bindingReason,
    candidates: z.array(text).optional(),
  }),
  ...withLean({
    ...passingReference,
    reason: z.literal('recovered-occurrence'),
  }),
  z.strictObject({
    ...passingReference,
    reason: z.literal('recovered-occurrence'),
    bindingSourceRange,
    bindingOrigin: GraphSourceOriginSchema,
  }),
  ...withLean({
    ...passingReference,
    reason: z.literal('scope-not-assessed'),
  }),
  ...withLean({
    ...passingReference,
    reason: z.literal('binding-unrepresented'),
    bindingSourceRange,
    bindingOrigin: GraphSourceOriginSchema,
  }),
  ...withLean({
    ...site,
    ...unsupportedArgumentSlotShape,
    edge: z.literal('passes'),
    reason: z.literal('unsupported-argument-form'),
  }),
  ...withLean({
    ...site,
    ...unsupportedArgumentGroupShape,
    edge: z.literal('passes'),
    reason: z.literal('unsupported-argument-group'),
  }),
]);

export const GraphLinkageSchema = z
  .strictObject({
    linked: count,
    eligible: count,
    excluded: count,
    sites: count,
    ratio: z.number().min(0).max(1).nullable(),
    population: z.literal('syntax-call-sites'),
  })
  .describe(
    "Syntax call sites, partitioned: sites = eligible + excluded. eligible, the ratio's denominator: linked plus unlinked sites whose name is declared in this scope. excluded: unlinked sites to external packages, names declared nowhere in the scope, or methods of a receiver whose seen type the scope does not declare. null ratio means no eligible sites. A name taken as a value is no site, so a ratio of 1 does not mean every use linked. This is not semantic recall."
  );

export const GraphExtractionSchema = z.strictObject({
  parsedFiles: count,
  reusedFiles: count,
  resumedFiles: count
    .optional()
    .describe(
      'Subset of reusedFiles recovered from an interrupted build checkpoint.'
    ),
  checkpointedFiles: count
    .optional()
    .describe('Files with durable extraction artifacts for this build.'),
  spilledBytes: count
    .optional()
    .describe(
      "Bytes of this build's durable extraction artifacts; excludes the final graph."
    ),
  memoryOnlyFiles: count
    .optional()
    .describe(
      'Files withheld from disk checkpoints; these must be parsed again after interruption.'
    ),
  maxSpillBytes: count
    .optional()
    .describe(
      'Retained checkpoint artifact budget per job; past it a file is linked from memory and not checkpointed. Excludes the final graph and linking memory.'
    ),
  maxMemoryOnlyBytes: count
    .optional()
    .describe(
      'Budget for encoded extraction facts that cannot be persisted; past it a file is linked from its decoded facts, and either way is parsed again after interruption.'
    ),
});

export const GraphCoverageSchema = z.strictObject({
  language: z
    .string()
    .optional()
    .describe(
      "Source language of the selected scope; absent when the scope spans several languages or none, and then warning names each language's call extraction."
    ),
  linkage: GraphLinkageSchema.optional().describe(
    'Graph-wide call-linking quality; stats states it once, results do not repeat it.'
  ),
  basis: z
    .enum(['syntax', 'syntax+scip'])
    .describe(
      'What the rows rest on. syntax: every call edge in scope, and every witness and unresolved site, comes from syntax facts; syntax+scip: the snapshot was built with a SCIP index (graphBuild.scip); the calls it resolved carry resolution scip (via scip), every other row is a syntax fact.'
    ),
  callExtraction: z
    .enum(['supported', 'unsupported', 'notAssessed'])
    .describe(
      "Snapshot-recorded extraction capability for this language; does not describe another language's coverage."
    ),
  warning: z.string().optional(),
});

export const GraphEvidenceResultsSchema = z.union([
  z.looseObject({
    operation: z
      .enum([
        'stats',
        'find',
        'candidates',
        'node',
        'symbols',
        'deps',
        'dependents',
        'callers',
        'callees',
        'walk',
        'path',
        'cycles',
        'hubs',
        'map',
        'diagnostics',
        'stale',
        'issues',
        'impact',
        'drift',
        'cochange',
      ])
      .optional(),
  }),
  z.looseObject({
    operation: z.literal('witnesses'),
    rows: z.array(GraphWitnessSchema).optional(),
    filteredByConfidence: disclosure(
      count
        .optional()
        .describe(
          "Matching calls, uses, inherits or passes left out because their confidence is below the query's confidence; lower it to list them. Omitted when none."
        )
    ),
  }),
  z.looseObject({
    operation: z.literal('unresolved'),
    rows: z.array(GraphUnresolvedSiteSchema).optional(),
  }),
]);
