// What an MCP host lists for a tool is written by lean-protocols: its bytes,
// and the meaning of core's schema, unchanged.
import {
  DIRECT_TOOL_DEFINITIONS,
  gatedViews,
  publishedInputSchema,
} from '@octocodeai/octocode-core/schema';
import { simplifyJsonSchema } from '@octocodeai/octocode-lean-protocols';
import { describe, expect, it } from 'vitest';
import { LEAN_JSON_OPTIONS } from '../scripts/tool-contract/presentation.ts';
import { at, tool as presented, type Json } from './cli-presentation-fixture.ts';

const isJson = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const gatedOf = (mcp: Json, key: string): Json =>
  at(mcp, 'gatedViews', key, 'inputSchema');

/**
 * A schema with its local references read in place and the two shapes
 * lean-protocols writes shorter spelled one way: `anyOf [object, null]` is
 * `type: [object, null]`, and `additionalProperties: {}` is its absence.
 */
function meaning(root: Json): unknown {
  const defs = isJson(root.$defs) ? root.$defs : {};
  const read = (node: unknown): unknown => {
    if (Array.isArray(node)) return node.map(read);
    if (!isJson(node)) return node;
    if (typeof node.$ref === 'string') {
      const { $ref: _ref, ...beside } = node;
      const target = defs[node.$ref.slice('#/$defs/'.length)];
      return read({ ...(isJson(target) ? target : {}), ...beside });
    }
    const { $defs: _, anyOf, additionalProperties, ...rest } = node;
    const open =
      isJson(additionalProperties) && !Object.keys(additionalProperties).length;
    const [only, none, ...more] = Array.isArray(anyOf) ? anyOf.map(read) : [];
    const nullable =
      !more.length &&
      isJson(only) &&
      isJson(none) &&
      typeof only.type === 'string' &&
      JSON.stringify(none) === '{"type":"null"}';
    return {
      ...Object.fromEntries(
        Object.entries(rest).map(([key, value]) => [key, read(value)])
      ),
      ...(nullable
        ? { ...only, type: [only.type, 'null'] }
        : anyOf !== undefined && { anyOf: read(anyOf) }),
      ...(additionalProperties !== undefined &&
        !open && { additionalProperties: read(additionalProperties) }),
    };
  };
  return read(root);
}

describe.each(DIRECT_TOOL_DEFINITIONS.map(tool => [tool.name, tool] as const))(
  '%s',
  (name, tool) => {
    const mcp = at(presented(name), 'mcp');
    const pairs: [string, Json, Json][] = [
      ['inputSchema', at(mcp, 'inputSchema'), publishedInputSchema(tool)],
      ...Object.entries(gatedViews(tool)).map(
        ([key, { inputSchema }]): [string, Json, Json] => [
          `without ${key}`,
          gatedOf(mcp, key),
          inputSchema,
        ]
      ),
    ];

    it.each(pairs)('%s is what lean-protocols writes', (_, schema, core) => {
      expect(JSON.stringify(schema)).toBe(
        JSON.stringify(simplifyJsonSchema(core, LEAN_JSON_OPTIONS))
      );
    });

    it.each(pairs)("%s means what core's schema means", (_, schema, core) => {
      expect(meaning(schema)).toEqual(meaning(core));
    });
  }
);
