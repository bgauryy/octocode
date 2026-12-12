import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { toLeanSchema } from '../src/index.js';
import { simplifyJsonSchema } from '../src/simplify.js';
import type { JsonSchemaNode, SimplifyOptions } from '../src/types.js';

const toLeanJsonSchema = (schema: z.ZodType, json?: SimplifyOptions): JsonSchemaNode =>
  toLeanSchema(schema, { json }).json;

/** Every `$ref` in a lean schema must point at the root or at one of its own `$defs`. */
function expectRefsResolve(root: JsonSchemaNode): void {
  const defs = (root.$defs ?? {}) as Record<string, unknown>;
  const visit = (node: unknown): void => {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) return node.forEach(visit);
    const ref = (node as JsonSchemaNode).$ref;
    if (typeof ref === 'string' && ref !== '#') {
      expect(ref).toMatch(/^#\/\$defs\//);
      expect(defs).toHaveProperty([ref.slice('#/$defs/'.length)]);
    }
    Object.values(node).forEach(visit);
  };
  visit(root);
  expect(JSON.stringify(root)).not.toContain('Recursive<');
}

describe('simplifyJsonSchema (lean & strict modes)', () => {
  it('strips $schema, ±MAX_SAFE_INTEGER on z.int(), and redundant Zod 4 format regexes', () => {
    const schema = z.object({
      count: z.int(),
      email: z.email(),
      id: z.uuid(),
      ts: z.iso.datetime(),
      url: z.url(),
    });

    const lean = toLeanJsonSchema(schema);
    expect(lean.$schema).toBeUndefined();

    const props = lean.properties as Record<string, Record<string, unknown>>;
    expect(props.count).toEqual({ type: 'integer' });
    expect(props.email).toEqual({ type: 'string', description: 'fmt:email' });
    expect(props.id).toEqual({ type: 'string', description: 'fmt:uuid' });
    expect(props.ts).toEqual({ type: 'string', description: 'fmt:date-time' });
    expect(props.url).toEqual({ type: 'string', description: 'fmt:uri' });
  });

  it('preserves custom regex inside Zod 4 primitive allOf (z.email().regex(...))', () => {
    const schema = z.object({
      corpEmail: z.email().regex(/@acme\.com$/).describe('Corporate email'),
    });

    const lean = toLeanJsonSchema(schema);
    const props = lean.properties as Record<string, Record<string, unknown>>;
    expect(props.corpEmail?.type).toBe('string');
    expect(props.corpEmail?.description).toBe('Corporate email (fmt:email, regex:/@acme\\.com$/)');

    const unfolded = toLeanJsonSchema(schema, { foldBoundsIntoDescription: false });
    const uProps = unfolded.properties as Record<string, Record<string, unknown>>;
    expect(uProps.corpEmail?.format).toBe('email');
    expect(uProps.corpEmail?.pattern).toBe('@acme\\.com$');
  });

  it('tells Zod built-in patterns from custom ones by exact match, not by prefix', () => {
    const uuidLike = /^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-XYZ)$/;
    const schema = z.object({
      id: z.string().regex(uuidLike),
      batch: z.ulid().regex(/^01/),
    });

    const res = toLeanSchema(schema);
    const props = res.json.properties as Record<string, Record<string, unknown>>;
    expect(props.id?.description).toBe(`regex:/${uuidLike.source}/`);
    expect(props.batch?.description).toBe('fmt:ulid, regex:/^01/');
    expect(res.signature).toBe(`{ id: str</${uuidLike.source}/>, batch: str<ulid,/^01/> }`);
  });

  it('drops the safe-integer bound Zod adds to a one-sided z.int() range', () => {
    const schema = z.object({ page: z.int().min(1) });
    const folded = toLeanJsonSchema(schema).properties as Record<string, unknown>;
    expect(folded.page).toEqual({ type: 'integer', description: '≥1' });
    const unfolded = toLeanJsonSchema(schema, { foldBoundsIntoDescription: false });
    expect((unfolded.properties as Record<string, unknown>).page).toEqual({ type: 'integer', minimum: 1 });
  });

  it('keeps every custom pattern as a keyword when bounds are not folded', () => {
    const schema = z.object({ code: z.string().regex(/a/).regex(/b/) });
    const unfolded = toLeanJsonSchema(schema, { foldBoundsIntoDescription: false });
    const props = unfolded.properties as Record<string, Record<string, unknown>>;
    expect(props.code).toEqual({ type: 'string', allOf: [{ pattern: 'a' }, { pattern: 'b' }] });
  });

  it('folds string length, exclusive numeric bounds, multipleOf, array bounds, default, and .meta({ rule })', () => {
    const schema = z.object({
      code: z.string().length(5),
      slug: z.string().min(2).max(20).regex(/^[a-z]+$/),
      score: z.number().gt(0).lt(100).multipleOf(0.5),
      tags: z.array(z.string()).min(1).max(3),
      exactItems: z.array(z.string()).length(2),
      limit: z.int().min(1).max(50).default(10).describe('Max items'),
      window: z
        .object({ start: z.int(), end: z.int() })
        .meta({ rule: 'end > start', rules: ['both non-negative'] }),
    });

    const lean = toLeanJsonSchema(schema);
    const props = lean.properties as Record<string, Record<string, unknown>>;
    expect(props.code?.description).toBe('len:5');
    expect(props.slug?.description).toBe('regex:/^[a-z]+$/, len:2..20');
    expect(props.score?.description).toBe('(0..100), step:0.5');
    expect(props.tags?.description).toBe('items:1..3');
    expect(props.exactItems?.description).toBe('items:2');
    expect(props.limit?.description).toBe('Max items ([1..50], default:10)');
    expect(props.window?.description).toBe('rule:end > start, rule:both non-negative');
  });

  it('collapses nullable enum anyOf into type array with null in enum', () => {
    const schema = z.object({
      scope: z.enum(['local', 'repo']).nullable().default('local').describe('Search scope'),
    });

    const lean = toLeanJsonSchema(schema);
    const props = lean.properties as Record<string, Record<string, unknown>>;
    expect(props.scope).toEqual({
      type: ['string', 'null'],
      enum: ['local', 'repo', null],
      description: 'Search scope (default:"local")',
    });
  });

  it('inlines acyclic $ref/$defs and keeps recursive z.lazy() cycles as $ref', () => {
    const acyclic = simplifyJsonSchema({
      $schema: 'https://json-schema.org/draft/2020-12/schema',
      type: 'object',
      properties: {
        filter: { $ref: '#/$defs/Filter' },
      },
      required: ['filter'],
      $defs: {
        Filter: {
          type: 'object',
          properties: { ext: { type: 'string' } },
          required: ['ext'],
        },
      },
    });
    expect(acyclic.$defs).toBeUndefined();
    expect((acyclic.properties as Record<string, unknown>).filter).toEqual({
      type: 'object',
      properties: { ext: { type: 'string' } },
      required: ['ext'],
    });

    type Node = { val: string; next?: Node };
    const NodeSchema: z.ZodType<Node> = z.lazy(() =>
      z.object({ val: z.string(), next: NodeSchema.optional() }),
    );
    const lean = toLeanJsonSchema(z.object({ root: NodeSchema }));
    expectRefsResolve(lean);
    const rootRef = (lean.properties as Record<string, JsonSchemaNode>).root!.$ref as string;
    const nodeDef = (lean.$defs as Record<string, JsonSchemaNode>)[rootRef.slice('#/$defs/'.length)]!;
    expect((nodeDef.properties as Record<string, unknown>).next).toEqual({ $ref: rootRef });
  });

  it('keeps a default written beside a $ref, whether the $ref is inlined or kept', () => {
    const input: JsonSchemaNode = {
      type: 'object',
      properties: {
        responseChars: { $ref: '#/$defs/Positive', default: 8000 },
        limit: { $ref: '#/$defs/Positive', description: 'Rows.' },
        page: { $ref: '#/$defs/Positive' },
        mode: { $ref: '#/$defs/Mode', default: 'fast' },
      },
      $defs: {
        Positive: {
          type: 'integer',
          minimum: 1,
          maximum: 1000000,
          description: 'A positive count up to a million.',
        },
        Mode: { type: 'string', enum: ['fast', 'slow'] },
      },
    };
    const folded = simplifyJsonSchema(structuredClone(input));
    expectRefsResolve(folded);
    expect(folded.properties).toEqual({
      responseChars: { $ref: '#/$defs/Positive', description: 'default:8000' },
      limit: { $ref: '#/$defs/Positive', description: 'Rows.' },
      page: { $ref: '#/$defs/Positive' },
      mode: { type: 'string', enum: ['fast', 'slow'], description: 'default:"fast"' },
    });
    const kept = simplifyJsonSchema(structuredClone(input), { foldBoundsIntoDescription: false });
    expect(kept.properties).toEqual({
      responseChars: { $ref: '#/$defs/Positive', default: 8000 },
      limit: { $ref: '#/$defs/Positive', description: 'Rows.' },
      page: { $ref: '#/$defs/Positive' },
      mode: { type: 'string', enum: ['fast', 'slow'], default: 'fast' },
    });
  });

  it('keeps z.json() recursion exact and smaller than z.toJSONSchema()', () => {
    const root = toLeanSchema(z.json());
    expectRefsResolve(root.json);
    expect(root.stats.jsonBytes).toBeLessThan(root.stats.rawBytes);
    const rootArray = (root.json.anyOf as JsonSchemaNode[]).find((b) => b.type === 'array')!;
    expect(rootArray.items).toEqual({ $ref: '#' });

    const nested = toLeanJsonSchema(z.object({ data: z.json() }));
    expectRefsResolve(nested);
    const dataRef = (nested.properties as Record<string, JsonSchemaNode>).data!.$ref as string;
    const def = (nested.$defs as Record<string, JsonSchemaNode>)[dataRef.slice('#/$defs/'.length)]!;
    const defArray = (def.anyOf as JsonSchemaNode[]).find((b) => b.type === 'array')!;
    expect(defArray.items).toEqual({ $ref: dataRef });
  });

  it('flattens object allOf intersections and handles strictObject, looseObject, record, and tuple', () => {
    const intersected = simplifyJsonSchema({
      allOf: [
        { type: 'object', properties: { a: { type: 'string' } }, required: ['a'] },
        {
          type: 'object',
          properties: { b: { type: 'integer' } },
          required: ['b'],
          additionalProperties: false,
        },
      ],
      description: 'Merged',
    });
    expect(intersected).toEqual({
      type: 'object',
      properties: { a: { type: 'string' }, b: { type: 'integer' } },
      required: ['a', 'b'],
      description: 'Merged',
    });

    const schema = z.object({
      strictObj: z.strictObject({ a: z.string() }),
      looseObj: z.looseObject({ b: z.string() }),
      rec: z.record(z.enum(['us', 'eu']), z.number()),
      tup: z.tuple([z.string(), z.int()]).rest(z.boolean()),
    });

    const leanDefault = toLeanJsonSchema(schema);
    const dProps = leanDefault.properties as Record<string, Record<string, unknown>>;
    expect(dProps.strictObj?.additionalProperties).toBeUndefined();
    expect(dProps.looseObj?.additionalProperties).toBeUndefined();
    expect(dProps.rec?.propertyNames).toEqual({ type: 'string', enum: ['us', 'eu'] });
    expect(dProps.rec?.additionalProperties).toEqual({ type: 'number' });
    expect(Array.isArray(dProps.tup?.prefixItems)).toBe(true);
    expect(dProps.tup?.items).toEqual({ type: 'boolean' });

    const leanStrict = toLeanJsonSchema(schema, { preserveStrict: true });
    const sProps = leanStrict.properties as Record<string, Record<string, unknown>>;
    expect(sProps.strictObj?.additionalProperties).toBe(false);
  });

  it('projects fixed objects in strict mode (additionalProperties: false, all required, optional widened to null, unions intact)', () => {
    const schema = z.object({
      req: z.string(),
      opt: z.int().optional(),
      optUnion: z.union([z.string(), z.number()]).optional(),
      rollout: z.discriminatedUnion('strategy', [
        z.object({ strategy: z.literal('immediate'), force: z.boolean().optional() }),
        z.object({ strategy: z.literal('canary'), weightPct: z.int() }),
      ]),
    });

    const strict = toLeanJsonSchema(schema, {
      mode: 'strict',
      flattenDiscriminatedUnions: true, // must be ignored in strict mode
    });

    expect(strict.additionalProperties).toBe(false);
    expect(strict.required).toEqual(['req', 'opt', 'optUnion', 'rollout']);

    const props = strict.properties as Record<string, Record<string, unknown>>;
    expect(props.opt?.type).toEqual(['integer', 'null']);
    expect(props.optUnion?.type).toEqual(['string', 'number', 'null']);
    expect(Array.isArray(props.rollout?.oneOf)).toBe(true);

    const rolloutOneOf = props.rollout?.oneOf as Record<string, unknown>[] | undefined;
    const firstBranch = rolloutOneOf?.[0];
    expect(firstBranch?.additionalProperties).toBe(false);
    expect(firstBranch?.required).toEqual(['strategy', 'force']);
  });

  it('supports opt-in discriminated union flattening in lean mode', () => {
    const schema = z.object({
      rollout: z.discriminatedUnion('strategy', [
        z.object({ strategy: z.literal('immediate'), force: z.boolean().default(false) }),
        z.object({ strategy: z.literal('canary'), weightPct: z.int().min(5).max(95) }),
      ]),
    });

    const flat = toLeanJsonSchema(schema, { flattenDiscriminatedUnions: true });
    const rollout = (flat.properties as Record<string, Record<string, unknown>>).rollout!;
    expect(rollout.type).toBe('object');
    expect(rollout.required).toEqual(['strategy']);
    expect(String(rollout.description)).toContain("Tagged union on 'strategy'");
    expect((rollout.properties as Record<string, unknown>).weightPct).toBeDefined();
    expect((rollout.properties as Record<string, unknown>).force).toBeDefined();
  });

  it('handles Draft-07 definitions, single-sided bounds, strict widening edge cases, and non-discriminated unions', () => {
    const draft07 = simplifyJsonSchema({
      definitions: {
        Item: { type: 'string', minLength: 2 },
      },
      type: 'object',
      properties: {
        a: { $ref: '#/definitions/Item', description: 'Ref desc' },
        b: { type: 'number', minimum: 1 },
        c: { type: 'number', maximum: 10 },
        d: { type: 'array', items: { type: 'string' }, minItems: 1 },
        e: { oneOf: [{ type: 'string' }, { type: 'null' }], description: 'Nullable oneOf' },
        f: {
          oneOf: [
            { type: 'object', properties: { k: { const: 'x' } } },
            { type: 'object', properties: { k: { const: 'x' } } },
          ],
        },
        g: { anyOf: [{ type: 'string' }, { type: 'boolean' }] },
      },
      required: ['a'],
    });

    const props = draft07.properties as Record<string, Record<string, unknown>>;
    expect(props.a).toEqual({ type: 'string', description: 'Ref desc (len:≥2)' });
    expect(props.b?.description).toBe('≥1');
    expect(props.c?.description).toBe('≤10');
    expect(props.d?.description).toBe('items:≥1');
    expect(props.e).toEqual({ type: ['string', 'null'], description: 'Nullable oneOf' });
    expect(Array.isArray(props.f?.oneOf)).toBe(true);
    expect(Array.isArray(props.g?.anyOf)).toBe(true);

    // Strict mode widening across null, enum, anyOf, oneOf, and untyped {}
    const strictEdge = simplifyJsonSchema(
      {
        type: 'object',
        properties: {
          alreadyNull: { type: 'null' },
          optEnum: { type: 'string', enum: ['a', 'b'] },
          optAnyOf: { anyOf: [{ type: 'string' }, { type: 'number' }] },
          optOneOf: { oneOf: [{ type: 'string' }, { type: 'boolean' }] },
          optUntyped: {},
          optArrayItems: { type: 'array', items: [{ type: 'string' }] },
        },
        required: [],
      },
      { mode: 'strict' },
    );
    const sProps = strictEdge.properties as Record<string, Record<string, unknown>>;
    expect(sProps.alreadyNull?.type).toBe('null');
    expect(sProps.optEnum?.enum).toEqual(['a', 'b', null]);
    expect((sProps.optAnyOf?.anyOf as unknown[] | undefined)?.length).toBe(3);
    expect((sProps.optOneOf?.oneOf as unknown[] | undefined)?.length).toBe(3);
    expect(Array.isArray(sProps.optUntyped?.anyOf)).toBe(true);
    expect(Array.isArray(sProps.optArrayItems?.items)).toBe(true);

    // Discriminated union with 1-element enum discriminator + non-discriminated single branch + already-nullable array type
    const enumDisc = simplifyJsonSchema(
      {
        oneOf: [
          { type: 'object', properties: { kind: { enum: ['a'] }, x: { type: 'string' } }, required: ['kind', 'x'] },
          { type: 'object', properties: { kind: { enum: ['b'] }, y: { type: 'number' } }, required: ['kind'] },
        ],
      },
      { flattenDiscriminatedUnions: true },
    );
    expect(enumDisc.type).toBe('object');
    expect(enumDisc.required).toEqual(['kind']);

    const strictAllOf = simplifyJsonSchema(
      {
        allOf: [
          { type: 'object', properties: { a: { type: ['string', 'null'] } }, required: [] },
        ],
        rule: 'custom rule',
      },
      { mode: 'strict' },
    );
    expect(strictAllOf.additionalProperties).toBe(false);
    expect(strictAllOf.description).toBe('rule:custom rule');
  });
});
