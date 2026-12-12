import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { toLeanSchema } from '../src/index.js';
import { assertZod4Schema, extractZod4JsonSchema } from '../src/zod4.js';

describe('Zod 4 boundary guard', () => {
  it('accepts valid Zod 4 schemas', () => {
    const schema = z.object({ id: z.string() });
    expect(() => assertZod4Schema(schema)).not.toThrow();
    const raw = extractZod4JsonSchema(schema);
    expect(raw.type).toBe('object');
  });

  it('rejects Zod v3-shaped objects and non-schema inputs', () => {
    const zodV3Like = { _def: { typeName: 'ZodString' }, safeParse: () => ({ success: true }) };
    expect(() => assertZod4Schema(zodV3Like)).toThrow(TypeError);
    expect(() => assertZod4Schema(null)).toThrow(TypeError);
    expect(() => assertZod4Schema({ type: 'string' })).toThrow(TypeError);
    expect(() => assertZod4Schema('not a schema')).toThrow(TypeError);
    expect(() => toLeanSchema(zodV3Like as unknown as z.ZodType)).toThrow(TypeError);
  });

  it('extracts wire-input side of pipelines and degrades unrepresentable types to {}', () => {
    const schema = z.object({
      when: z.string().transform((s) => new Date(s)),
      rawDate: z.date(),
      big: z.bigint(),
      prefaulted: z.string().min(1).prefault('hi'),
    });
    const raw = extractZod4JsonSchema(schema);
    const props = raw.properties as Record<string, Record<string, unknown>>;
    expect(props.when?.type).toBe('string');
    expect(props.rawDate).toEqual({});
    expect(props.big).toEqual({});
    expect(props.prefaulted?.default).toBe('hi');
  });
});
