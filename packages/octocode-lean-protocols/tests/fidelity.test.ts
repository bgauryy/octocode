import { describe, expect, it, vi } from 'vitest';
import { z } from 'zod';
import {
  createLeanTool,
  simplifyJsonSchema,
  toLeanSchema,
  toLeanZod,
  validateProtocol,
} from '../src/index.js';
import type { JsonSchemaNode } from '../src/types.js';

const strict = { mode: 'strict' } as const;
const keywords = { foldBoundsIntoDescription: false, preserveStrict: true };

describe('Zod 4 projection fidelity', () => {
  it('keeps both intersection operands, including collisions, arrays and incompatible types', () => {
    for (const schema of [
      z.string().min(2).and(z.string().max(5)),
      z.array(z.string()).and(z.array(z.literal('a'))),
      z.string().and(z.number()),
      z.object({ x: z.number().min(2) }).and(z.object({ x: z.number().max(5) })),
    ]) {
      const raw = z.toJSONSchema(schema, { io: 'input' });
      const { json } = toLeanSchema(schema, { json: keywords });
      const { $schema: _draft, ...expected } = raw;
      expect(json).toEqual(expected);
    }
    expect(toLeanSchema(z.string().and(z.number())).signature).toBe('str & num');
    expect(toLeanSchema(z.number().multipleOf(3).multipleOf(4)).signature).toContain('4');
  });

  it('retains parent fields, colliding constraints and boolean schemas beside allOf', () => {
    const raw = {
      type: 'object',
      properties: { id: { type: 'boolean' } },
      allOf: [
        { type: 'object', properties: { n: { minimum: 3 } } },
        { type: 'object', properties: { n: { maximum: 5 } } },
        false,
      ],
    };
    expect(simplifyJsonSchema(raw, keywords)).toEqual(raw);
    expect(simplifyJsonSchema({ type: 'string', allOf: [{ enum: ['ok'] }] })).toEqual({
      type: 'string',
      allOf: [{ enum: ['ok'] }],
    });
  });

  it('keeps custom patterns even for a known format', () => {
    const schema = z.email({ pattern: /^team@/ });
    expect(toLeanSchema(schema).json.description).toContain('regex:/^team@/');
    expect(toLeanSchema(schema).signature).toContain('^team@');
    expect(toLeanSchema(schema, { json: keywords }).json.pattern).toBe('^team@');
  });

  it('keeps nullable literals satisfiable and independent inner and outer annotations', () => {
    expect(toLeanSchema(z.literal('x').nullable()).json).toEqual({
      type: ['string', 'null'],
      enum: ['x', null],
    });
    const schema = z.string().min(2).describe('inner').nullable().default('abc').describe('outer');
    const lean = toLeanSchema(schema).json;
    for (const fact of ['inner', 'outer', 'len:≥2', 'default:"abc"'])
      expect(lean.description).toContain(fact);
    expect(toLeanSchema(schema, { json: keywords }).json.default).toBe('abc');
  });

  it('does not confuse an external reference with a local name or orphan refs in schema maps', () => {
    const external = 'https://example.org/schema/Entry';
    const raw = {
      type: 'object',
      $defs: { Entry: { type: 'integer' } },
      patternProperties: { '^x': { $ref: '#/$defs/Entry' } },
      additionalProperties: { $ref: external },
    };
    expect(simplifyJsonSchema(raw)).toEqual({
      type: 'object',
      patternProperties: { '^x': { type: 'integer' } },
      additionalProperties: { $ref: external },
    });
    const entry = z.object({ id: z.int() }).meta({ id: 'PatternEntry' });
    const record = z.looseRecord(z.string().regex(/^x/), entry);
    expect(toLeanSchema(record).signature).toContain('id: int');
    expect(toLeanSchema(z.object({ ok: z.boolean() }).catchall(z.number())).signature).toContain('num');
  });

  it('preserves special keys as data and resolves escaped names', () => {
    const props = { ['__proto__']: { type: 'boolean' }, constructor: { $ref: '#/$defs/a~1b~0' } };
    const json = simplifyJsonSchema({
      type: 'object',
      properties: props,
      $defs: { 'a/b~': { type: 'string' } },
    });
    expect(Object.keys(json.properties as object)).toEqual(Object.keys(props));
    expect(json.properties).toEqual({ ['__proto__']: { type: 'boolean' }, constructor: { type: 'string' } });
  });

  it('normalizes only synthetic nulls across tuples, records, tagged unions and recursive roots', () => {
    const row = z.object({
      value: z.int().default(3),
      label: z.literal('x').optional(),
      note: z.unknown().optional(),
    });
    const schema = z.object({
      choice: z.discriminatedUnion('kind', [
        row.extend({ kind: z.literal('a') }),
        z.object({ kind: z.literal('b'), value: z.null() }),
      ]),
      rows: z.tuple([row]).rest(row),
      rec: z.record(z.string(), row),
      nested: row.nullable(),
    });
    const input = { value: null, label: null, note: null };
    const result = { value: 3, note: null };
    const payload = {
      choice: { kind: 'a', ...input },
      rows: [input, input],
      rec: { a: input },
      nested: input,
    };
    expect(validateProtocol(schema, payload, strict)).toEqual({
      ok: true,
      data: {
        choice: { kind: 'a', ...result },
        rows: [result, result],
        rec: { a: result },
        nested: result,
      },
    });
    expect(
      toLeanZod(schema, strict).parse({ ...payload, choice: { kind: 'b', value: null } }).choice,
    ).toEqual({ kind: 'b', value: null });
    expect(input.value).toBeNull();
    const props = toLeanSchema(row, { json: strict }).json.properties as Record<string, JsonSchemaNode>;
    expect(props.label?.enum).toEqual(['x', null]);
    const tree = z.object({
      n: z.number().default(1),
      get children(): z.ZodArray<typeof tree> {
        return z.array(tree);
      },
    });
    expect(validateProtocol(tree, { n: null, children: [{ n: null, children: [] }] }, strict)).toEqual({
      ok: true,
      data: { n: 1, children: [{ n: 1, children: [] }] },
    });
  });

  it('validates async checks and transformations exactly once before invoking a handler', async () => {
    const check = vi.fn(async (value: string) => value === 'ok');
    const schema = z
      .string()
      .refine(check)
      .transform(async (v) => v.length);
    const handler = vi.fn((v: number) => v);
    const tool = createLeanTool({ name: 'async', description: '', schema, handler });
    expect(await tool.call('bad')).toMatchObject({ isError: true });
    expect(handler).not.toHaveBeenCalled();
    expect(await tool.call('ok')).toEqual({ isError: false, content: 2 });
    expect(check).toHaveBeenCalledTimes(2);
    expect(handler).toHaveBeenCalledExactlyOnceWith(2);
  });

  it('scopes a nested wrapped recursive schema to its own root', () => {
    const raw = z.toJSONSchema(z.object({ value: toLeanZod(z.json()) }), { io: 'input' });
    expect(JSON.stringify(raw)).not.toContain('"$ref":"#"');
    expect(raw.$defs).toBeDefined();
  });
});
