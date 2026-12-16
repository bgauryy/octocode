import { describe, expect, it } from 'vitest';
import {
  queryRow,
  renderSignature,
  signatureLegend,
} from '../scripts/tool-contract/compact-schema.ts';
import { at, tools } from './cli-presentation-fixture.ts';

describe('compact CLI help from MCP discovery', () => {
  it('uses the actual listed query row and keeps its local definitions in scope', () => {
    for (const tool of tools) {
      const mcp = at(tool, 'mcp');
      for (const view of [mcp, ...Object.values(mcp.gatedViews ?? {})]) {
        const input = at(view, 'inputSchema');
        const row = queryRow(input);
        const { $defs, ...body } = row;
        expect(body).toEqual(at(input, 'properties', 'queries', 'items'));
        expect($defs).toEqual(input.$defs);
      }
    }
    expect(() => queryRow({})).toThrow(/queries/);
  });

  it('keeps recursive and escaped references finite without mutating the listing', () => {
    const ref = { $ref: '#/$defs/a~1b~0' };
    const schema = {
      type: 'object',
      properties: { root: ref },
      $defs: { 'a/b~': { type: 'object', properties: { next: ref } } },
    };
    const before = structuredClone(schema);
    const { signature } = renderSignature(schema);
    expect(signature.match(/next\?:/g)).toHaveLength(1);
    expect(signature).toContain('root?:');
    expect(schema).toEqual(before);
    expect(() => renderSignature(ref)).toThrow(/reference/);
  });

  it('preserves implicit string bounds for record keys', () => {
    const { signature } = renderSignature({
      type: 'object',
      propertyNames: { maxLength: 64 },
      additionalProperties: { type: 'boolean' },
    });
    expect(signature).toBe('Record<str<len:≤64>, bool>');
  });

  it('keeps distinct definitions separate even when their names need escaping', () => {
    const { signature } = renderSignature({
      type: 'object',
      properties: {
        a: { $ref: '#/$defs/key-1' },
        b: { $ref: '#/$defs/key.1' },
        c: { $ref: '#/$defs/T0' },
      },
      $defs: {
        'key-1': { enum: ['a'] },
        'key.1': { enum: ['b'] },
        T0: { enum: ['c'] },
      },
    });
    const labels = Array.from(
      signature.matchAll(/^type (\w+) =/gm),
      match => match[1]
    );
    expect(new Set(labels).size).toBe(3);
  });

  it('keeps explicit constraints and never guesses an unsupported keyword', () => {
    const schema = {
      type: 'object',
      properties: {
        'odd-key': { type: 'number', exclusiveMinimum: 0, maximum: 1 },
        mode: { enum: ['one', 'two'], default: 'one' },
        deny: false,
      },
      required: ['odd-key'],
      additionalProperties: false,
    };
    const { signature, notations } = renderSignature(schema);
    expect(signature).toContain('"odd-key": num(0..1]');
    expect(signature).toContain('mode?: "one"|"two" = "one"');
    expect(signature).toContain('deny?: never');
    expect(signatureLegend(notations)).toContain('optional');
    expect(() => renderSignature({ type: 'string', unknownCheck: 1 })).toThrow(
      /unknownCheck/
    );
    expect(() =>
      renderSignature({
        $defs: { n: { type: 'number' } },
        $ref: '#/$defs/n',
        maximum: 2,
      })
    ).toThrow(/maximum/);
  });
});
