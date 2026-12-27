import {
  registerToolOutputs,
  type ToolOutput,
} from '@octocodeai/octocode-core/authoring';
import { GraphSnapshotSchema } from './rows/collections.ts';
import { GRAPH_TOOL_DATA_SCHEMAS, GraphFreshnessSchema } from './rows/index.ts';

const SHARED_SNAPSHOT =
  'The snapshot every row of this response answers from; a row states its own only when it differs.';

export const graphOutputs: Readonly<Record<string, ToolOutput>> = {
  graphBuild: { data: GRAPH_TOOL_DATA_SCHEMAS.graphBuild },
  graphQuery: {
    data: GRAPH_TOOL_DATA_SCHEMAS.graphQuery,
    envelope: {
      graph: GraphSnapshotSchema.optional().describe(SHARED_SNAPSHOT),
      freshness: GraphFreshnessSchema.optional().describe(SHARED_SNAPSHOT),
    },
  },
};

registerToolOutputs(graphOutputs);
