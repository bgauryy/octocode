import { z } from 'zod';
import {
  atLeast,
  createBulkQuerySchema,
  parserGlobs,
  sharedLocalSearchFields,
  type ToolDefinition,
  workedExample,
} from '@octocodeai/octocode-core/authoring';
import { path } from './fields.ts';

/** One scope per call. */
const GRAPH_BUILD_QUERIES = 1;

const QuerySchema = z
  .strictObject({
    path,
    exclude: sharedLocalSearchFields.exclude.describe(
      'Extra globs to skip, relative to path.'
    ),
    defaultExcludes: sharedLocalSearchFields.defaultExcludes,
    includeIgnored: sharedLocalSearchFields.includeIgnored,
    includeHidden: sharedLocalSearchFields.includeHidden,
    keep: atLeast(1)
      .default(3)
      .describe('Snapshots kept per scope; older ones are pruned.'),
    refresh: z
      .boolean()
      .default(false)
      .describe('Rebuild an unchanged scope; drops an unfinished checkpoint.'),
    parserGlobs,
  })
  .meta({ examples: [{ path: '.' }] });

export const graphBuild: ToolDefinition = {
  name: 'graphBuild',
  title: 'Build Code Graph',
  description: `<when>Build or refresh a path's import and call graph for graphQuery. One symbol's users: lspSearch.</when>${workedExample({ path: '.' })}
Writes .octocode/graph in workspace. path: directory, or one file (no importers). To graph a clone, set OCTOCODE_GRAPH_HOME (MCP/CLI env or home .env).`,
  schema: QuerySchema,
  input: createBulkQuerySchema(QuerySchema, {
    maxQueries: GRAPH_BUILD_QUERIES,
  }),
};
