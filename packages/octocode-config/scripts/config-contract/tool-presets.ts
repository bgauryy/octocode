// Tool presets: each non-default preset is declared once as a selector over the tool contract
// (declaration/presets.ts); this module resolves it into the explicit, ordered tool list the
// contract emits, and describes the tools the settings page counts.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { ToolPresetSelector } from './schema.ts';

export type ToolEntry = {
  name: string;
  section: string;
  family: string;
  beta: boolean;
};

const TOOL_CONTRACT = fileURLToPath(
  new URL('../../contract/tool-contract.json', import.meta.url)
);

/** Every tool of the tool contract, in contract order. */
export function readTools(): ToolEntry[] {
  const parsed: { tools: ToolEntry[] } = JSON.parse(
    readFileSync(TOOL_CONTRACT, 'utf8')
  );
  return parsed.tools.map(({ name, section, family, beta }) => ({
    name,
    section,
    family,
    beta,
  }));
}

/** Released tools: a beta tool joins no preset. */
export const releasedTools = (tools: ToolEntry[]): ToolEntry[] =>
  tools.filter(tool => !tool.beta);

/** The released tools a selector keeps: each stated property must match. */
export function selectTools(
  select: ToolPresetSelector,
  tools: ToolEntry[]
): string[] {
  return releasedTools(tools)
    .filter(
      tool =>
        (select.section === undefined || tool.section === select.section) &&
        (select.family === undefined || tool.family === select.family) &&
        (select.names === undefined || select.names.includes(tool.name))
    )
    .map(tool => tool.name);
}
