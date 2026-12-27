// Core's MCP instructions and routing with the graph tools' routes joined in.
// The graph contract loads first: core builds its registries once, on load.
// oxlint-disable-next-line import/no-unassigned-import -- loading it registers the graph tools
import '../../../octocode-graph/contract/index.ts';
export * from '@octocodeai/octocode-core/mcp';
export { clasify, TOOL_DEFINITIONS } from './clasify.ts';
