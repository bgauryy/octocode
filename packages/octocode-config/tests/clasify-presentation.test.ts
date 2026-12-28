import { describe, expect, it } from 'vitest';
import * as schema from '../src/contracts/schema.ts';
import * as mcp from '../src/contracts/mcp.ts';
import * as core from '@octocodeai/octocode-core/schema';
import * as instructions from '@octocodeai/octocode-core/mcp';
import { at } from './cli-presentation-fixture.ts';

const name = core.TOOL_NAMES.CLASIFY;
const direct = schema.DIRECT_TOOL_DEFINITIONS.find(tool => tool.name === name)!;

describe('clasify presentation', () => {
  it('serves the original core definitions, presentations and validators unchanged', () => {
    expect(schema.DIRECT_TOOL_DEFINITIONS).toBe(core.DIRECT_TOOL_DEFINITIONS);
    expect(schema.TOOL_DEFINITIONS).toBe(core.TOOL_DEFINITIONS);
    expect(mcp.MCP_INSTRUCTION_PARTS).toBe(instructions.MCP_INSTRUCTION_PARTS);
    expect(mcp.RESEARCH_ROUTING).toBe(instructions.RESEARCH_ROUTING);
    expect(schema.clasify).toBe(core.clasify);
    expect(mcp.clasify).toBe(core.clasify);
    expect(schema.publishedInputSchema).toBe(core.publishedInputSchema);
    expect(schema.publishedRowSchema).toBe(core.publishedRowSchema);
    expect(schema.selectedRowSchemas).toBe(core.selectedRowSchemas);
    expect(schema.toolVariants).toBe(core.toolVariants);
    expect(schema.getPublicToolCatalog).toBe(core.getPublicToolCatalog);
  });

  it('can preview the published example in an empty workspace', () => {
    const examples = direct.description.match(/^Example: (.+)$/gm) ?? [];
    expect(examples).toHaveLength(1);
    const input = JSON.parse(examples[0]!.slice('Example: '.length));
    expect(direct.inputSchema.safeParse(input).success).toBe(true);
    expect(input.queries).toMatchObject([
      { preview: true, maxRequests: 1, each: true, content: expect.any(Array) },
    ]);
    const { content } = input.queries[0];
    expect(content.length).toBeGreaterThan(1);
    expect(new Set(content).size).toBe(content.length);
  });

  it('previews every CLI form against supplied content or the repository README', () => {
    const variants = schema.toolVariants(direct);
    expect(variants.length).toBeGreaterThan(0);
    for (const { example } of variants) {
      expect(example).toMatchObject({ preview: true });
      expect(direct.inputSchema.safeParse({ queries: [example] }).success).toBe(
        true
      );
      if (example?.operation !== 'models') expect(example?.maxRequests).toBe(1);
      if (example?.source || example?.resources)
        expect(JSON.stringify(example)).toContain('README.md');
    }
    for (const tool of core.DIRECT_TOOL_DEFINITIONS) {
      if (tool.name !== name)
        expect(schema.toolVariants(tool)).toEqual(core.toolVariants(tool));
    }
  });

  it('gates search guidance independently and distinguishes first-round and retry costs', () => {
    const [gate] = direct.gatedClauses!;
    expect(gate!.needs).toBe(core.TOOL_NAMES.LOCAL_SEARCH);
    expect(direct.description.split(gate!.text)).toHaveLength(2);
    expect(gate!.text).not.toContain('Example:');
    expect(gate!.otherwise).toBeTruthy();
    expect(gate!.otherwise).not.toContain(gate!.needs);
    const fields = at(schema.publishedRowSchema(direct), 'properties');
    expect(at(fields, 'maxRequests').description).toMatch(/first round/i);
    expect(at(fields, 'maxRequests').description).toMatch(/retr/i);
  });

  it('uses the same context fields in the MCP row and every CLI operation that supports them', () => {
    const row = schema.publishedRowSchema(direct);
    const listed = at(
      schema.publishedInputSchema(direct),
      'properties',
      'queries',
      'items'
    );
    expect(at(listed, 'properties', 'background')).toEqual(
      at(row, 'properties', 'background')
    );
    const background = at(row, 'properties', 'background').description;
    expect(background).toBeTruthy();
    for (const selected of Object.values(schema.selectedRowSchemas(direct))) {
      const properties = at(selected, 'properties');
      if ('background' in properties)
        expect(at(properties, 'background').description).toEqual(background);
    }
  });
});
