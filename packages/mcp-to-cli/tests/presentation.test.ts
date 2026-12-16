import { expect, it } from 'vitest';
import { constraints, fieldSummary, schemaType } from '../src/presentation.js';

it('combines field types across branches, with local pointers, optional fields and a cycle', () => {
  const schema = {
    $defs: { 'row/one': { properties: { score: { type: 'integer' }, label: { type: 'string' } }, required: ['score'] } },
    properties: {
      rows: { type: 'array', items: { oneOf: [
        { $ref: '#/$defs/row~1one' },
        { properties: { score: { type: 'number' }, labels: { type: 'array', items: { type: 'string' } } }, required: ['score', 'labels'] },
        { $ref: '#' },
      ] } },
    },
  };
  expect(fieldSummary(schema, ['rows', ''], true)).toBe('  score: int|number   labels: string[]');
  expect(fieldSummary(schema, ['rows', ''])).toContain('label: string');
  expect(fieldSummary(null)).toBe('');
  expect(schemaType({ $ref: '#/%' }, schema)).toBe('json');
  expect(schemaType({ allOf: [{ type: 'integer' }, { type: 'integer' }] }, schema)).toBe('int');
  expect(schemaType({ enum: [1, 2, null] }, schema)).toBe('number|null');
  expect(schemaType({ type: 'array', items: { anyOf: [{ type: 'string' }, { const: null }] } }, schema)).toBe('(string|null)[]');
  const loop = { type: 'array', items: { $ref: '#' } };
  expect(schemaType(loop, loop)).toBe('json[]');
});

it('wraps between fields and keeps explicit bounds and formats', () => {
  const properties = Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`column${i}`, { type: 'boolean' }]));
  const text = fieldSummary({ properties });
  expect(text.split('\n').every(line => line.length <= 88)).toBe(true);
  expect(text.match(/column\d+: boolean/g)).toHaveLength(12);
  expect(constraints({ exclusiveMinimum: 0, exclusiveMaximum: 10 })).toBe('(>0, <10)');
  expect(constraints({ minLength: 2, maxLength: 2, format: 'country' })).toBe('(2 chars, country)');
  expect(constraints({ maxItems: 3 })).toBe('(≤3 items)');
});
