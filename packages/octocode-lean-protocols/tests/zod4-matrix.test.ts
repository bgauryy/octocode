import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { toLeanSchema } from '../src/index.js';

describe('Zod 4 API support matrix', () => {
  const matrix: Record<string, z.ZodType> = {
    string: z.string(),
    number: z.number(),
    int: z.int(),
    int32: z.int32(),
    int64: z.int64(),
    float32: z.float32(),
    float64: z.float64(),
    boolean: z.boolean(),
    bigint: z.bigint(),
    symbol: z.symbol(),
    undefined: z.undefined(),
    null: z.null(),
    void: z.void(),
    any: z.any(),
    unknown: z.unknown(),
    never: z.never(),
    date: z.date(),
    nan: z.nan(),
    email: z.email(),
    uuid: z.uuid(),
    uuidv4: z.uuidv4(),
    uuidv7: z.uuidv7(),
    url: z.url(),
    httpUrl: z.httpUrl(),
    hostname: z.hostname(),
    emoji: z.emoji(),
    base64: z.base64(),
    base64url: z.base64url(),
    hex: z.hex(),
    jwt: z.jwt(),
    nanoid: z.nanoid(),
    cuid: z.cuid(),
    cuid2: z.cuid2(),
    ulid: z.ulid(),
    ipv4: z.ipv4(),
    ipv6: z.ipv6(),
    cidrv4: z.cidrv4(),
    cidrv6: z.cidrv6(),
    e164: z.e164(),
    isoDatetime: z.iso.datetime(),
    isoDate: z.iso.date(),
    isoTime: z.iso.time(),
    isoDuration: z.iso.duration(),
    stringbool: z.stringbool(),
    templateLiteral: z.templateLiteral(['v', z.int(), '.', z.int()]),
    literal: z.literal('ok'),
    literalMulti: z.literal(['a', 'b', 1]),
    enumArr: z.enum(['x', 'y']),
    enumObj: z.enum({ A: 'a', B: 'b' }),
    array: z.array(z.string()).min(1).max(3),
    tuple: z.tuple([z.string(), z.int()]).rest(z.boolean()),
    object: z.object({ a: z.string(), b: z.int().optional() }),
    strictObject: z.strictObject({ a: z.string() }),
    looseObject: z.looseObject({ a: z.string() }),
    record: z.record(z.string(), z.number()),
    partialRecord: z.partialRecord(z.enum(['a', 'b']), z.number()),
    looseRecord: z.looseRecord(z.string().regex(/^x_/), z.number()),
    union: z.union([z.string(), z.number()]),
    discriminatedUnion: z.discriminatedUnion('k', [
      z.object({ k: z.literal('a'), v: z.string() }),
      z.object({ k: z.literal('b'), n: z.int() }),
    ]),
    xor: z.xor([z.object({ a: z.string() }), z.object({ b: z.number() })]),
    intersection: z.intersection(z.object({ a: z.string() }), z.object({ b: z.number() })),
    map: z.map(z.string(), z.number()),
    set: z.set(z.string()),
    file: z.file(),
    json: z.json(),
    promise: z.promise(z.string()),
    custom: z.custom((v) => typeof v === 'string'),
    optional: z.string().optional(),
    exactOptional: z.object({ a: z.string().exactOptional() }),
    nonoptional: z.string().optional().nonoptional(),
    nullable: z.string().nullable(),
    nullish: z.string().nullish(),
    defaultVal: z.string().default('hi'),
    prefaultVal: z.string().prefault('hi'),
    catchVal: z.string().catch('fallback'),
    readonlyObj: z.object({ a: z.string() }).readonly(),
    branded: z.string().brand<'UserId'>(),
    pipe: z.string().pipe(z.string().min(3)),
    preprocess: z.preprocess((v) => String(v), z.string()),
    transform: z.string().transform((s) => s.length),
    codec: z.codec(z.iso.datetime(), z.date(), {
      decode: (s) => new Date(s),
      encode: (d) => d.toISOString(),
    }),
    coerceNumber: z.coerce.number(),
    refine: z.string().refine((s) => s.length > 0, { error: 'non-empty' }),
  };

  it('compiles every Zod 4 constructor to lean JSON and a signature, both smaller than z.toJSONSchema()', () => {
    expect(Object.keys(matrix).length).toBeGreaterThanOrEqual(68);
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
    expect(toLeanSchema(z.iso.time({ precision: 3 })).json).toEqual({ type: 'string', description: 'fmt:time' });
    expect(toLeanSchema(z.json()).signature).toBe(
      'str | num | bool | null | self[] | Record<str, self>',
    );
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
