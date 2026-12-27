import {
  ArgumentReferenceFormSchema,
  ParseAssessmentSchema,
  recordKeys,
  SourceByteRangeSchema,
} from '@octocodeai/octocode-core/authoring-output';
import { z } from 'zod';
import { GraphSourceOriginSchema } from './sources.ts';

const count = z.number().int().nonnegative();
const text = z.string().min(1);

const recipient = z.strictObject({
  occurrenceId: text.describe(
    'Standalone source occurrence of the call-like expression; independent of a named-call fact or semantic recipient identity.'
  ),
  sourceRange: SourceByteRangeSchema.describe(
    "Complete call-like expression, including its arguments, in this sourceOrigin unit's UTF-8 representation."
  ),
  sourceOrigin: GraphSourceOriginSchema,
});
const slot = {
  groupIndex: count.describe('Zero-based syntactic argument-group index.'),
  index: count.describe(
    'Zero-based slot index within its group; not a resolved parameter position.'
  ),
  label: text.optional().describe('Keyword label written on this argument.'),
};

const argumentSiteEvidenceShape = {
  recipient,
  sourceRange: SourceByteRangeSchema.describe(
    "Complete argument slot, including labels and wrappers, in its sourceOrigin unit's UTF-8 representation."
  ),
  sourceOrigin: GraphSourceOriginSchema,
  parseAssessment: ParseAssessmentSchema,
};

export const argumentReferenceEvidenceShape = {
  ...argumentSiteEvidenceShape,
  argument: z.strictObject({ ...slot, form: ArgumentReferenceFormSchema }),
  targetName: text.describe(
    'Syntax-normalized reference spelling; does not establish a canonical binding or callable type.'
  ),
  selectionByteRange: SourceByteRangeSchema.describe(
    "Selected reference-name span in selectionOrigin's unit representation."
  ),
  selectionOrigin: GraphSourceOriginSchema,
};

export const unsupportedArgumentSlotShape = {
  ...argumentSiteEvidenceShape,
  construct: text.describe(
    'Adapter-reported unsupported construct; the exact syntax is retained by sourceRange.'
  ),
  argument: z.strictObject({ ...slot, form: z.literal('unsupported') }),
  reason: z.literal('unsupported-argument-form'),
};

export const unsupportedArgumentGroupShape = {
  ...argumentSiteEvidenceShape,
  construct: unsupportedArgumentSlotShape.construct,
  sourceRange: SourceByteRangeSchema.describe(
    "Complete unsupported argument-group container in its sourceOrigin unit's UTF-8 representation; individual slots were not enumerated."
  ),
  argument: z.strictObject({
    groupIndex: slot.groupIndex,
    form: z.literal('unsupportedGroup'),
  }),
  reason: z.literal('unsupported-argument-group'),
};

const counts = z.strictObject({
  sites: count,
  groups: count,
  slots: count,
  directReferences: count,
  nonReferenceValues: count,
  unsupportedSlots: count,
  unsupportedGroups: count,
});
const languageCoverage = z.discriminatedUnion('extraction', [
  z.strictObject({
    extraction: z.literal('supported'),
    referenceForms: z.array(ArgumentReferenceFormSchema).min(1),
    counts: counts
      .optional()
      .describe(
        'Observed snapshot counts, when recorded. Slots partition into directReferences, nonReferenceValues and unsupportedSlots; unsupported groups have no enumerated slots.'
      ),
  }),
  z.strictObject({ extraction: z.enum(['unsupported', 'notAssessed']) }),
]);

export const ArgumentCoverageSchema = z
  .strictObject({
    scope: z.literal('snapshot'),
    population: z.literal('syntax-argument-slots'),
    byLanguage: recordKeys(z.record(z.string(), languageCoverage)),
  })
  .describe(
    'Snapshot-recorded argument extraction and supported forms, independent of call linkage. Counts describe the snapshot, not filtered rows; snapshot cuts still apply. Omitted counts are unavailable, not zero.'
  );
