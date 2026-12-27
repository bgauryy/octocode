import { describe, expect, it } from 'vitest';
import * as schema from '../src/contracts/schema.ts';
import * as mcp from '../src/contracts/mcp.ts';
import * as core from '@octocodeai/octocode-core/schema';
import * as instructions from '@octocodeai/octocode-core/mcp';
import { at } from './cli-presentation-fixture.ts';

const name = core.TOOL_NAMES.CLASIFY;
const direct = schema.DIRECT_TOOL_DEFINITIONS.find(tool => tool.name === name)!;

function withoutNotes(value: unknown) {
  return JSON.stringify(value, (key, item) =>
    key === 'description' && typeof item === 'string' ? undefined : item
  );
}

describe('clasify presentation', () => {
  it('changes only clasify discovery and keeps the original validators', () => {
    expect(schema.DIRECT_TOOL_DEFINITIONS.map(t => t.name)).toEqual(
      core.DIRECT_TOOL_DEFINITIONS.map(t => t.name)
    );
    for (const [i, tool] of core.DIRECT_TOOL_DEFINITIONS.entries()) {
      if (tool.name === name) continue;
      expect(schema.DIRECT_TOOL_DEFINITIONS[i] === tool, tool.name).toBe(true);
    }
    for (const [key, definition] of Object.entries(core.TOOL_DEFINITIONS)) {
      if (key !== name)
        expect(
          Reflect.get(schema.TOOL_DEFINITIONS, key) === definition,
          key
        ).toBe(true);
    }
    expect(
      mcp.MCP_INSTRUCTION_PARTS === instructions.MCP_INSTRUCTION_PARTS
    ).toBe(true);
    expect(mcp.RESEARCH_ROUTING === instructions.RESEARCH_ROUTING).toBe(true);
    expect(schema.clasify.schema === core.clasify.schema).toBe(true);
    expect(schema.clasify.input === core.clasify.input).toBe(true);
    expect(schema.clasify.description === core.clasify.description).toBe(false);
    expect(mcp.clasify).toBe(schema.clasify);
    expect(direct.description).toEqual(schema.clasify.description);
    expect(
      schema.getPublicToolCatalog().tools.find(t => t.name === name)
        ?.description
    ).toEqual(direct.description);
  });

  it('changes only annotations in every published schema', () => {
    for (const tool of core.DIRECT_TOOL_DEFINITIONS) {
      const project = tool.name === name ? withoutNotes : JSON.stringify;
      const views = (source: typeof core) => [
        source.publishedInputSchema(tool),
        source.publishedRowSchema(tool),
        source.selectedRowSchemas(tool),
      ];
      expect(project(views(schema)) === project(views(core)), tool.name).toBe(
        true
      );
    }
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
    expect(background).not.toEqual(
      at(core.publishedRowSchema(direct), 'properties', 'background')
        .description
    );
    for (const selected of Object.values(schema.selectedRowSchemas(direct))) {
      const properties = at(selected, 'properties');
      if ('background' in properties)
        expect(at(properties, 'background').description).toEqual(background);
    }
  });
});
