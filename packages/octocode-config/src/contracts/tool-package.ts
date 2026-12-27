import { graphPack } from '../../../octocode-graph/contract/index.ts';

const graphTools = new Set<string>(
  graphPack.tools.map(({ definition }) => definition.name)
);

/** The CLI and MCP distribution that owns this tool's public entry points. */
export function toolPackage(name: string): 'octocode-mcp' | 'octocode-graph' {
  return graphTools.has(name) ? 'octocode-graph' : 'octocode-mcp';
}
