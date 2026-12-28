import { describe, expect, it } from 'vitest';
import { Ajv2020 } from 'ajv/dist/2020.js';
import { z } from 'zod';
import { graphQuery } from '../graph-query.ts';
import { published } from './support.ts';

const schema = published('graphQuery');
const accepts = new Ajv2020({ strict: false }).compile(schema);

describe('graphQuery symbols', () => {
  it("lists every symbol, one target's, or a file group's, with the witnesses source list", () => {
    for (const row of [
      { operation: 'symbols' },
      { operation: 'symbols', target: 'src/a.ts' },
      { operation: 'symbols', target: ['src/a.ts', 'src/b.ts'], kind: 'file' },
    ]) {
      expect(graphQuery.schema.safeParse(row).success).toBe(true);
      expect(accepts({ queries: [row] })).toBe(true);
    }
    const list = Array.from({ length: 100 }, (_, i) => `f${i}.ts`);
    expect(
      graphQuery.schema.safeParse({ operation: 'symbols', target: list })
        .success
    ).toBe(true);
    expect(
      graphQuery.schema.safeParse({
        operation: 'symbols',
        target: [...list, 'one-more.ts'],
      }).success
    ).toBe(false);
    expect(
      graphQuery.schema.safeParse({ operation: 'symbols', target: [] }).success
    ).toBe(false);
  });

  it('declares the same target field for symbols, witnesses and unresolved', () => {
    const union = graphQuery.schema;
    if (!(union instanceof z.ZodUnion))
      throw new Error('graphQuery is a union');
    const targetFor = (operation: string) =>
      union.options
        .filter(form => form instanceof z.ZodObject)
        .find(form => {
          const literal = form.shape.operation;
          return literal instanceof z.ZodLiteral && literal.value === operation;
        })?.shape.target;
    expect(targetFor('symbols')).toBeDefined();
    expect(targetFor('symbols')).toBe(targetFor('witnesses'));
    expect(targetFor('symbols')).toBe(targetFor('unresolved'));
  });
});
