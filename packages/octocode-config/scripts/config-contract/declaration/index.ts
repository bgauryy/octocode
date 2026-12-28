// The authored config contract. `contractFromDeclaration` is the only way it becomes data.
import {
  contractSchema,
  type Contract,
  type ContractInput,
} from '../schema.ts';
import { environment } from './environment.ts';
import { toolPresets } from './presets.ts';
import { sections } from './sections.ts';
import { readTools, selectTools } from '../tool-presets.ts';

/** Validates the declaration against the schema and returns it with its authored key order. */
export function contractFromDeclaration(): Contract {
  const declaration: ContractInput & Contract = {
    $schema: './config-contract.schema.json',
    config: { fileName: '.octocoderc', runtimeSurfaces: ['mcp', 'cli'] },
    environment,
    toolPresets: resolveToolPresets(),
    sections,
  };
  contractSchema.parse(declaration);
  assertPresetsMatchSetting(declaration);
  return declaration;
}

/** Each declared selector with the tool names it keeps in the tool contract. */
function resolveToolPresets(): Contract['toolPresets'] {
  const tools = readTools();
  return Object.fromEntries(
    Object.entries(toolPresets).map(([name, select]) => {
      const names = selectTools(select, tools);
      if (select.names && names.length !== select.names.length)
        throw new Error(`Tool preset ${name} contains an unavailable tool.`);
      if (names.length === 0)
        throw new Error(`Tool preset ${name} selects no released tool.`);
      return [name, { select, tools: names }];
    })
  );
}

/** `tools.preset` takes the default plus exactly the declared presets. */
function assertPresetsMatchSetting(contract: Contract): void {
  const [fallback, ...named] =
    contract.sections.tools?.fields.preset?.values ?? [];
  const declared = Object.keys(contract.toolPresets);
  if (
    fallback !== 'default' ||
    named.length !== declared.length ||
    !named.every(name => declared.includes(name))
  )
    throw new Error(
      `tools.preset values must be "default" plus the declared presets (${declared.join(', ')}).`
    );
}
