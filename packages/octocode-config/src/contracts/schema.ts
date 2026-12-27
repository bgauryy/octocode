// In-repo hub for the tool-contract schema surface. Zod schemas are authored in
// @octocodeai/octocode-core, and for the graph tools in
// packages/octocode-graph/contract; they are joined here, so every Octocode
// surface imports contracts from "@octocodeai/config/schema". Native's Rust
// types are generated from the same contract (scripts/generate-tool-contract.ts).
// The graph contract loads first: core builds its registries once, on load.
// oxlint-disable-next-line import/no-unassigned-import -- loading it registers the graph tools
import '../../../octocode-graph/contract/index.ts';
export * from '@octocodeai/octocode-core/schema';
export { toolPackage } from './tool-package.ts';
export {
  clasify,
  TOOL_DEFINITIONS,
  DIRECT_TOOL_DEFINITIONS,
  getPublicToolCatalog,
  toolVariants,
  publishedInputSchema,
  publishedRowSchema,
  selectedRowSchemas,
} from './clasify.ts';
