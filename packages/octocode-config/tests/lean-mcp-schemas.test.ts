// What an MCP host lists for a tool is written by lean-protocols: its bytes,
// and the meaning of core's schema, unchanged.
import {
  DIRECT_TOOL_DEFINITIONS,
  gatedViews,
  publishedInputSchema,
} from '@octocodeai/octocode-core/schema';
import { simplifyJsonSchema } from '@octocodeai/octocode-lean-protocols';
import Ajv2020 from 'ajv/dist/2020.js';
import { describe, expect, it } from 'vitest';
import { LEAN_JSON_OPTIONS } from '../scripts/tool-contract/presentation.ts';
import { at, tool as presented, type Json } from './cli-presentation-fixture.ts';

const gatedOf = (mcp: Json, key: string): Json =>
  at(mcp, 'gatedViews', key, 'inputSchema');

// Validate the actual generated document independently. The canonical Zod
// schema still owns cross-field admission beyond flat discovery.
const ajv = new Ajv2020({ strict: false, validateFormats: false });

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
      expect(schema).toEqual(core);
      const accepts = ajv.compile(core);
      const served = ajv.compile(schema);
      const sample = JSON.parse(tool.description.match(/Example: (.*)/)?.[1] ?? 'null');
      expect(accepts(sample), JSON.stringify(accepts.errors)).toBe(true);
      const [row] = sample.queries;
      const probes = [
        sample,
        null,
        { ...sample, extra: true },
        { queries: [] },
        { queries: [null] },
        { queries: [{ ...row, unknownKey: true }] },
        { queries: Array(101).fill(row) },
        { ...sample, responseChars: -1 },
        ...Object.keys(row).map(key => ({ queries: [{ ...row, [key]: null }] })),
      ];
      for (const probe of probes) {
        expect(served(probe), JSON.stringify(probe)).toBe(accepts(probe));
      }
      expect(served({ ...sample, extra: true })).toBe(false);
      expect(served({ queries: [null] })).toBe(false);
    });
  }
);
