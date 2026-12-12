import { Ajv2020 } from 'ajv/dist/2020.js';
import { it, expect } from 'vitest';
import { z } from 'zod';
import { simplifyJsonSchema, toLeanSchema } from '../src/index.js';
import { matrix } from './zod4-fixture.js';

const json = { mode: 'preserve' } as const;
const samples = [
  null,
  0,
  1,
  2,
  3,
  -1,
  -5,
  2.5,
  10,
  21,
  true,
  false,
  Number.MAX_SAFE_INTEGER + 1,
  '',
  'a',
  'b',
  'ok',
  'yes',
  'abc',
  'team@',
  '12',
  'USD',
  'a@b.com',
  '2020-12-12',
  '2020-12-12T00:00:00Z',
  '00:00:00',
  'https://example.org',
  '0'.repeat(64),
  [],
  [1],
  ['a'],
  ['a', 2],
  ['a', 2, true],
  {},
  { a: 1 },
  { a: 'hi' },
  { id: 'hi', extra: true },
  { k: 'a', v: 'x' },
  { k: 'b', n: 1 },
  { name: 'root', children: [] },
];

it('preserve mode agrees with the Zod export under independent draft 2020-12 validation', () => {
  // Ignore format annotations on both sides. Regex constraints still have to hold.
  const ajv = new Ajv2020({ strict: false, validateFormats: false });
  for (const [name, schema] of Object.entries(matrix)) {
    const raw = z.toJSONSchema(schema, { io: 'input', unrepresentable: 'any' });
    const lean = toLeanSchema(schema, { json: { ...json, unrepresentable: 'any' } }).json;
    const original = ajv.compile(raw);
    const compact = ajv.compile(lean);
    expect(
      samples.map((v) => compact(v)),
      name,
    ).toEqual(samples.map((v) => original(v)));
  }
});

it('only compacts redundant assertions and leaves annotations and reference targets intact', () => {
  const raw = {
    type: 'object',
    propertyNames: { type: 'string' },
    properties: { x: { anyOf: [{ type: 'number' }, { type: 'boolean' }] } },
    examples: [{ propertyNames: { type: 'string' } }],
    additionalProperties: false,
  };
  expect(simplifyJsonSchema(raw, json)).toEqual({
    type: 'object',
    properties: { x: { type: ['number', 'boolean'] } },
    examples: raw.examples,
    additionalProperties: false,
  });
  const linked = { ...raw, properties: { alias: { $ref: '#/propertyNames' } } };
  expect(simplifyJsonSchema(linked, json)).toEqual(linked);
  expect(toLeanSchema(z.never()).json).toEqual({ not: {} });
});

it('rejects unrepresentable values by default in preserve mode and retains the local validator', () => {
  expect(() => toLeanSchema(z.map(z.string(), z.date()), { json })).toThrow(/Map/);
  const schema = z.strictObject({ name: z.string().min(1), count: z.int(), email: z.email() });
  const result = toLeanSchema(schema, { json });
  expect(result.json).toEqual(z.toJSONSchema(schema, { io: 'input' }));
  expect(structuredClone(result)).toEqual({
    json: result.json,
    signature: result.signature,
    stats: result.stats,
  });
  expect(result.source().schema).toBe(schema);
});
