import { readFileSync } from 'node:fs';
import {
  clasify,
  directToolOutputSchema,
} from '@octocodeai/octocode-core/schema';
import { expect, it } from 'vitest';
import { buildToolTypesBundle } from '../scripts/tool-contract/bundle.ts';
import { isObject } from '../scripts/tool-contract/json.ts';
import { contractIr } from './contract-ir.ts';
import { openWireFields } from './open-wire-fields.ts';

const read = (file: string): string =>
  readFileSync(new URL(file, import.meta.url), 'utf8');

it('requires review for each new open wire field, even if another closes', () => {
  const { bundle } = buildToolTypesBundle(contractIr());
  if (!isObject(bundle.$defs)) throw new Error('No type definitions');
  const approved: string[] = JSON.parse(read('open-wire-fields.json'));
  expect(openWireFields(bundle.$defs)).toEqual(approved);
});

it('finds open elements, records and union arms without inspecting data or following cycles', () => {
  expect(
    openWireFields({
      Row: {
        type: 'object',
        additionalProperties: false,
        properties: {
          a: { type: 'array', items: {} },
          b: { type: 'array' },
          c: { type: 'object', additionalProperties: true },
          d: { anyOf: [{ type: 'integer' }, { description: 'free' }] },
          e: { type: 'array', items: { $ref: '#/$defs/Row' } },
          f: { type: 'string', default: { items: {} }, examples: [{}] },
          'g/h': true,
          constrained: { type: 'string', allOf: [{ pattern: '^prefix' }] },
          composed: {
            allOf: [{ properties: { values: { type: 'array', items: {} } } }],
          },
          h: { type: 'object', additionalProperties: { type: 'string' } },
        },
      },
    })
  ).toEqual([
    'Row/properties/a/items',
    'Row/properties/b/items',
    'Row/properties/c/additionalProperties',
    'Row/properties/composed/allOf/0/properties/values/items',
    'Row/properties/d/anyOf/1',
    'Row/properties/g~1h',
  ]);
});

it('agrees with the native output validator on serialized tool replies', () => {
  const cases: {
    id: string;
    tool: string;
    data: Record<string, unknown>;
    accepted: boolean;
  }[] = JSON.parse(read('wire-replies.json'));
  expect(cases.length).toBeGreaterThan(0);
  for (const { id, tool, data, accepted } of cases) {
    const reply = {
      results: [{ index: 0, data }],
    };
    const result = directToolOutputSchema(tool).safeParse(reply);
    expect(result.success, id).toBe(accepted);
    if (result.success) expect(result.data, id).toStrictEqual(reply);
  }
});

it('preserves heterogeneous caller JSON in classification inputs', () => {
  const row = {
    operation: 'evaluate',
    content: [false, null, 3, 'sample', { list: [false, 1] }],
    questions: {
      q: { type: 'noul', instructions: ['Inspect', { data: [1, false] }] },
    },
  };
  expect(clasify.schema.parse(row)).toStrictEqual(row);
});
