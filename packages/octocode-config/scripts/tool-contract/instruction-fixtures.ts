// Core's own composed instructions for chosen enabled-tool sets: the expected
// text of native's composer, never copied by hand. Native's test composes the
// presentation parts for each set and compares byte for byte.
import {
  MCP_INSTRUCTION_CORE_CHARS,
  MCP_INSTRUCTION_PARTS,
  mcpInstructions,
} from '@octocodeai/octocode-core/mcp';
import { DIRECT_TOOL_DEFINITIONS } from '@octocodeai/octocode-core/schema';

export interface InstructionFixture {
  readonly name: string;
  readonly enabled: readonly string[];
  /** Settings the set holds (path → value); a settings block is served for each match. */
  readonly settings: Readonly<Record<string, string>>;
  readonly text: string;
}

export interface InstructionFixtures {
  /** The host's cut: every enabled set's text, all on included, fits it. */
  readonly coreChars: number;
  readonly sets: readonly InstructionFixture[];
}

/**
 * One fixture per enabled-tool set: all on, none optional, local only, GitHub only, and each
 * optional tool alone added to the local set. The local set, not the plain one, keeps each such set
 * distinct from all on even when one tool is the only optional one. Then all on with every settings
 * block served, one set per value a setting serves a block for: the first is the longest text a
 * session can get.
 */
export function instructionFixtures(): InstructionFixtures {
  const tools = DIRECT_TOOL_DEFINITIONS.map(definition => definition.name);
  const optional = new Set<string>(
    MCP_INSTRUCTION_PARTS.blocks.map(block => block.tool)
  );
  const plain = tools.filter(tool => !optional.has(tool));
  const local = plain.filter(tool => /^(local|lsp|ast|structure)/.test(tool));
  // A setting can serve a block for several values: the first set takes
  // each setting's longest block, the next its next longest, so every
  // block is served by one set and the first is the longest text.
  const values = new Map<string, Array<{ value: string; chars: number }>>();
  for (const { setting, value, text } of MCP_INSTRUCTION_PARTS.settings) {
    values.set(setting, [
      ...(values.get(setting) ?? []),
      { value, chars: text.length },
    ]);
  }
  for (const list of values.values()) list.sort((a, b) => b.chars - a.chars);
  const rounds = Math.max(0, ...[...values.values()].map(list => list.length));
  const everySetting = Array.from(
    { length: rounds },
    (_, round): Record<string, string> =>
      Object.fromEntries(
        [...values].flatMap(([setting, list]) => {
          const pick = list[Math.min(round, list.length - 1)];
          return pick ? [[setting, pick.value]] : [];
        })
      )
  );
  const sets: Array<[string, string[], Record<string, string>]> = [
    ['all on', tools, {}],
    ['no optional tool', plain, {}],
    ['local only', local, {}],
    ['local text and read', ['localSearch', 'localFetch'], {}],
    ['structure and read', ['structureSearch', 'localFetch'], {}],
    ['search without reader', ['ghSearchCode'], {}],
    ['file only', ['localFetch'], {}],
    ['no readers', ['securityCheck'], {}],
    ['github only', plain.filter(tool => tool.startsWith('gh')), {}],
    ...[...optional].map((tool): [string, string[], Record<string, string>] => [
      `${tool} added to the local set`,
      [...local, tool],
      {},
    ]),
    ...everySetting.map(
      (settings, round): [string, string[], Record<string, string>] => [
        round === 0
          ? 'all on, every settings block'
          : `all on, every settings block, round ${round + 1}`,
        tools,
        settings,
      ]
    ),
  ];
  return {
    coreChars: MCP_INSTRUCTION_CORE_CHARS,
    sets: sets.map(([name, enabled, settings]) => ({
      name,
      enabled,
      settings,
      text: mcpInstructions(enabled, settings),
    })),
  };
}
