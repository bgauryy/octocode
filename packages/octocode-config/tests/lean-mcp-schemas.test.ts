// MCP lists core's published schemas byte for byte, including gated views.
import {
  DIRECT_TOOL_DEFINITIONS,
  gatedViews,
  publishedInputSchema,
} from '../src/contracts/schema.ts';
import Ajv2020 from 'ajv/dist/2020.js';
import { describe, expect, it } from 'vitest';
import {
  at,
  list,
  tool as presented,
  type Json,
} from './cli-presentation-fixture.ts';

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

    it.each(pairs)(
      '%s matches the exact bytes of the published input',
      (_, schema, core) => {
        expect(JSON.stringify(schema)).toBe(JSON.stringify(core));
      }
    );

    it.each(pairs)("%s means what core's schema means", (_, schema, core) => {
      expect(schema).toEqual(core);
      const accepts = ajv.compile(core);
      const served = ajv.compile(schema);
      // The presentation's first variant example: every tool has one, also
      // the GitHub preset tools whose descriptions carry no Example line.
      const variants = at(presented(name), 'views', 'variants').variants;
      const row = at(list(variants)[0], 'example');
      const sample = { queries: [row] };
      expect(accepts(sample), JSON.stringify(accepts.errors)).toBe(true);
      const probes = [
        sample,
        null,
        { ...sample, extra: true },
        { queries: [] },
        { queries: [null] },
        { queries: [{ ...row, unknownKey: true }] },
        { queries: Array(101).fill(row) },
        { ...sample, responseChars: -1 },
        ...Object.keys(row).map(key => ({
          queries: [{ ...row, [key]: null }],
        })),
      ];
      for (const probe of probes) {
        expect(served(probe), JSON.stringify(probe)).toBe(accepts(probe));
      }
      // The listing is open; admission refuses what it does not name.
      expect(tool.inputSchema.safeParse(sample).success).toBe(true);
      expect(tool.inputSchema.safeParse({ ...sample, extra: true }).success).toBe(false);
      expect(served({ queries: [null] })).toBe(false);
      const cursor = { cursor: 'issued' };
      expect(served(cursor)).toBe(true);
      // Every listing has `reasoning`; only clasify's, whose judge reads it, has `mainGoal`.
      const envelope = Object.keys(at(schema, 'properties'));
      expect(envelope).toContain('reasoning');
      expect(envelope.includes('mainGoal')).toBe(name === 'clasify');
      const brief = { reasoning: 'next page', mainGoal: 'same question' };
      expect(served({ ...cursor, ...brief })).toBe(true);
      expect(tool.inputSchema.safeParse({ ...sample, ...brief }).success).toBe(true);
      // Core leaves the cursor-versus-queries exclusion to native admission
      // (core's schema test pins that the published input has no if/then/else),
      // so these mean the same to both schemas; native refuses them.
      for (const either of [
        {},
        { reasoning: 'missing batch' },
        { ...cursor, ...sample },
        { ...cursor, responseChars: 200 },
      ]) {
        expect(served(either), JSON.stringify(either)).toBe(accepts(either));
      }
    });
  }
);
