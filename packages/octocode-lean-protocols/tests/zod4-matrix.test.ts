import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { matrix, fullSchema } from './zod4-fixture.js';
import { toLeanSchema, toLeanZod, validateProtocolAsync } from '../src/index.js';

describe('Zod 4 API support matrix', () => {
  it('compiles the Zod 4 matrix to lean JSON and a signature, both smaller than z.toJSONSchema()', () => {
    expect(Object.keys(matrix).length).toBeGreaterThanOrEqual(169);
    for (const [name, schema] of Object.entries(matrix)) {
      const res = toLeanSchema(schema);
      expect(res.json, name).toBeTypeOf('object');
      expect(res.signature.length, name).toBeGreaterThan(0);
      expect(res.stats.signatureBytes, name).toBeLessThan(res.stats.rawBytes);
      expect(res.stats.jsonBytes, name).toBeLessThan(res.stats.rawBytes);
    }
  });

  it('renders compact signatures for format, never, recursive and union types', () => {
    expect(toLeanSchema(z.float64()).signature).toBe('num');
    expect(toLeanSchema(z.hostname()).signature).toBe('str<hostname>');
    expect(toLeanSchema(z.emoji()).signature).toBe('str<emoji>');
    expect(toLeanSchema(z.hex()).signature).toBe('str<hex>');
    expect(toLeanSchema(z.never()).signature).toBe('never');
    expect(toLeanSchema(z.iso.time()).signature).toBe('str<time>');
    expect(toLeanSchema(z.iso.time({ precision: 3 })).json).toEqual({
      type: 'string',
      description: 'fmt:time',
    });
    expect(toLeanSchema(z.json()).signature).toBe('str | num | bool | null | self[] | Record<str, self>');
    expect(
      toLeanSchema(
        z.union([
          z.object({ shared: z.string(), a: z.int() }),
          z.object({ shared: z.string(), b: z.boolean() }),
        ]),
      ).signature,
    ).toBe('{ shared: str, a: int } | { shared: str, b: bool }');
  });
});

describe('Zod 4 API inventory and composition', () => {
  it('covers the concrete exported schema classes, with a tripwire for new classes', () => {
    const present = new Set(Object.values(matrix).map((s) => s.constructor.name));
    const nonConcrete = new Set([
      'ZodType',
      'ZodStringFormat',
      'ZodError',
      'ZodRealError',
      'ZodCompileAsyncError',
      'ZodCompileUnsupportedError',
    ]);
    expect(
      Object.entries(z)
        .filter(
          ([name, value]) =>
            name.startsWith('Zod') &&
            typeof value === 'function' &&
            !nonConcrete.has(name) &&
            !present.has(name),
        )
        .map(([name]) => name),
    ).toEqual([]);
  });

  it.each(Object.entries(matrix))(
    '%s keeps the original validator, raw export and input/output paths',
    async (name, schema) => {
      const wrapped = toLeanZod(schema);
      const result = toLeanSchema(wrapped);
      const source = result.source();
      expect(source.schema).toBe(schema);
      expect(source.json).toEqual(z.toJSONSchema(schema, { io: 'input', unrepresentable: 'any' }));
      expect(wrapped['~standard'].jsonSchema.input({ target: 'draft-2020-12' })).toEqual(result.json);
      for (const io of ['input', 'output'] as const) {
        for (const target of ['draft-07', 'draft-2020-12'] as const) {
          const projected = wrapped['~standard'].jsonSchema[io]({ target });
          expect(JSON.parse(JSON.stringify(projected)), name).toEqual(projected);
          const classic = z.toJSONSchema(wrapped, { io, target, unrepresentable: 'any' });
          const { $schema: _draft, ...body } = classic;
          expect(body).toEqual(projected);
        }
      }
      for (const value of [null, 'yes', 0, {}, []]) {
        const original = await schema.safeParseAsync(value);
        const actual = await validateProtocolAsync(wrapped, value);
        expect(actual.ok).toBe(original.success);
        if (actual.ok && original.success) expect(actual.data).toEqual(original.data);
        if (!actual.ok && !original.success)
          expect(actual.issues.map((i) => i.code)).toEqual(original.error.issues.map((i) => i.code));
      }
    },
  );

  it('retains every field in one export, preserves the snapshot and runs a real mixed payload', async () => {
    const result = toLeanSchema(fullSchema);
    expect(Object.keys(result.json.properties as object)).toEqual(Object.keys(matrix));
    const source = result.source();
    expect(source.json).toEqual(z.toJSONSchema(fullSchema, { io: 'input', unrepresentable: 'any' }));
    expect(JSON.parse(JSON.stringify(result))).toEqual({
      json: result.json,
      signature: result.signature,
      stats: result.stats,
    });
    source.json.properties = {};
    expect(Object.keys(result.source().json.properties as object)).toEqual(Object.keys(matrix));
    const payload = {
      string: 'abc',
      int: 2,
      asyncRefine: 'yes',
      asyncTransform: 'hello',
      coerceNumber: '4',
      recursive: { name: 'root', children: [] },
      map: new Map([['a', 4]]),
      set: new Set(['a']),
      bigint: 1n,
      date: new Date(0),
      codec: '2026-12-01T00:00:00Z',
      nullableLiteral: null,
      tuple: ['a', 1, true],
      scalarIntersection: 'xy',
    };
    const parsed = await validateProtocolAsync(fullSchema, payload);
    expect(parsed).toEqual({ ok: true, data: await fullSchema.parseAsync(payload) });
    expect(await validateProtocolAsync(fullSchema, { ...payload, asyncRefine: 'no' })).toMatchObject({
      ok: false,
    });
  });

  it('can refuse unsupported inputs and outputs instead of silently widening them', () => {
    const schema = z.object({ when: z.date() });
    const json = { unrepresentable: 'throw' } as const;
    expect(() => toLeanSchema(schema, { json })).toThrow(/Date/);
    expect(() => toLeanZod(schema, json)).toThrow(/Date/);
    const wrapped = toLeanZod(
      z.string().transform((s) => s.length),
      json,
    );
    expect(() => wrapped['~standard'].jsonSchema.output({ target: 'draft-07' })).toThrow(/Transform/);
    expect(toLeanSchema(z.unknown(), { json }).json).toEqual({});
  });
});
