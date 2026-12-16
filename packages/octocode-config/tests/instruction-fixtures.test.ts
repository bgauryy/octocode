import { describe, expect, it } from 'vitest';
import {
  MCP_INSTRUCTION_CORE_CHARS,
  MCP_INSTRUCTION_PARTS,
  mcpInstructions,
} from '@octocodeai/octocode-core/mcp';
import { instructionFixtures } from '../scripts/tool-contract/instruction-fixtures.ts';

describe('instruction fixtures', () => {
  const { coreChars, sets: fixtures } = instructionFixtures();

  it('cover all on, none optional, local only, GitHub only, each optional tool and every settings block', () => {
    const names = fixtures.map(fixture => fixture.name);
    const baseProfiles = [
      'all on',
      'no optional tool',
      'local only',
      'local text and read',
      'structure and read',
      'search without reader',
      'file only',
      'no readers',
      'github only',
    ];
    expect(names.slice(0, baseProfiles.length)).toEqual(baseProfiles);
    // One settings set per value a setting serves a block for.
    const perSetting = new Map<string, number>();
    for (const { setting } of MCP_INSTRUCTION_PARTS.settings)
      perSetting.set(setting, (perSetting.get(setting) ?? 0) + 1);
    const rounds = Math.max(0, ...perSetting.values());
    expect(fixtures).toHaveLength(
      baseProfiles.length + MCP_INSTRUCTION_PARTS.blocks.length + rounds
    );
    const settingSets = fixtures.slice(fixtures.length - rounds);
    for (const block of MCP_INSTRUCTION_PARTS.settings)
      expect(
        settingSets.some(fixture => fixture.text.includes(block.text)),
        `${block.setting}: ${block.value}`
      ).toBe(true);
    for (const fixture of settingSets)
      expect(fixture.text.length).toBeLessThanOrEqual(
        settingSets[0]?.text.length ?? 0
      );
    expect(new Set(fixtures.map(fixture => fixture.text)).size).toBe(
      fixtures.length
    );
  });

  it('includes each tip exactly once when a supported tool is enabled', () => {
    for (const { any, text } of MCP_INSTRUCTION_PARTS.tips) {
      const covered = new Set<boolean>();
      for (const { enabled, text: instructions, name } of fixtures) {
        const applies = any.some(tool => enabled.includes(tool));
        covered.add(applies);
        expect(instructions.split(text).length - 1, name).toBe(Number(applies));
      }
      expect(covered.size).toBe(2);
    }
  });

  it("carry core's own ceiling and stay within it", () => {
    expect(coreChars).toBe(MCP_INSTRUCTION_CORE_CHARS);
    for (const fixture of fixtures)
      expect(fixture.text.length, fixture.name).toBeLessThanOrEqual(coreChars);
  });

  it("hold core's composition for each enabled set", () => {
    for (const fixture of fixtures)
      expect(fixture.text).toBe(
        mcpInstructions(fixture.enabled, fixture.settings)
      );
  });
});
