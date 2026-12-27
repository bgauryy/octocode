import { z } from 'zod';
import { SourceOriginSchema } from '@octocodeai/octocode-core/authoring-output';

export const GraphSourceOriginSchema = z
  .union([
    SourceOriginSchema,
    z
      .literal('identity')
      .describe(
        "The paired span addresses unchanged UTF-8 bytes in this row's file and sourceDigest. No BOM, transformation, excluded region or other source contributes. The lean default; includeProvenance:true returns the origin object. Complex mappings stay explicit."
      ),
  ])
  .meta({
    id: 'OutputGraphSourceOrigin',
    title: 'GraphSourceOrigin',
    fieldClass: 'disclosure',
  });
