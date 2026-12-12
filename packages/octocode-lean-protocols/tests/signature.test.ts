import { describe, expect, it } from 'vitest';
import { z } from 'zod';
import { readFileSync } from 'node:fs';
import { renderSignature, SIGNATURE_LEGEND, signatureLegend, toLeanSchema } from '../src/index.js';
import type { SignatureNotation } from '../src/index.js';
import { toAgentSignature } from '../src/signature.js';
import type { SignatureOptions } from '../src/types.js';

const toLeanSignature = (schema: z.ZodType, signature?: SignatureOptions): string =>
  toLeanSchema(schema, { signature }).signature;

describe('toAgentSignature (TS-Compact DSL)', () => {
  it('renders primitives, inline constraints, enums, arrays, tuples, records, and defaults', () => {
    const schema = z.object({
      service: z.string().regex(/^[a-z0-9-]+$/).describe('Microservice slug'),
      env: z.enum(['staging', 'canary', 'prod']),
      replicas: z.int().min(1).max(50).default(3),
      ratio: z.number().gt(0).lt(1).multipleOf(0.1),
      emails: z.array(z.email()).min(1).max(5).optional(),
      pair: z.tuple([z.string(), z.int()]).rest(z.boolean()),
      regions: z.record(z.enum(['us', 'eu']), z.number()),
      scope: z.enum(['local', 'repo']).nullable().default('local'),
    });

    const sig = toLeanSignature(schema);
    expect(sig).toContain('service: str</^[a-z0-9-]+$/> /* Microservice slug */');
    expect(sig).toContain('env: "staging" | "canary" | "prod"');
    expect(sig).toContain('replicas?: int[1..50] = 3');
    expect(sig).toContain('ratio: num(0..1)(%0.1)');
    expect(sig).toContain('emails?: str<email>[1..5 items]');
    expect(sig).toContain('pair: [str, int, ...bool[]]');
    expect(sig).toContain('regions: Record<"us" | "eu", num>');
    expect(sig).toContain('scope?: "local" | "repo" | null = "local"');
  });

  it('keeps the root object note, renames def keys that are no identifier, and states key counts', () => {
    const sig = toAgentSignature({
      type: 'object',
      description: 'For a, b: only with op: x.',
      properties: {
        op: { enum: ['x', 'y'] },
        a: { $ref: '#/$defs/0' },
        b: { $ref: '#/$defs/0' },
        window: {
          type: 'object',
          properties: { from: { type: 'string' }, to: { type: 'string' } },
          minProperties: 1,
        },
      },
      required: ['op'],
      $defs: { '0': { type: 'array', items: { type: 'string' }, maxItems: 100 } },
    });
    expect(sig).toBe(
      [
        '{ op: "x" | "y", a?: str[≤100 items], b?: str[≤100 items], window?: { from?: str, to?: str, /* @rule: at least 1 key */ } } /* For a, b: only with op: x. */',
      ].join('\n'),
    );
    expect(
      toAgentSignature(
        { type: 'object', description: 'Note.', properties: { a: { type: 'string' } } },
        { includeDescriptions: false },
      ),
    ).toBe('{ a?: str }');
    // A union member's own text stays beside that member.
    expect(
      toAgentSignature({
        type: 'object',
        properties: {
          target: {
            description: 'What to read.',
            anyOf: [
              { type: 'string' },
              { type: 'array', items: { type: 'string' }, description: 'With operation: map.' },
            ],
          },
        },
      }),
    ).toBe('{ target?: str | str[] /* With operation: map. */ /* What to read. */ }');
  });

  it('renders discriminated unions with @switch(disc) in single-line and multiline modes', () => {
    const schema = z.object({
      rollout: z.discriminatedUnion('strategy', [
        z.object({ strategy: z.literal('immediate'), force: z.boolean().default(false) }),
        z.object({
          strategy: z.literal('canary'),
          weightPct: z.int().min(5).max(95),
          bakeMinutes: z.int().min(1).max(120),
        }),
      ]),
    });

    const single = toLeanSignature(schema);
    expect(single).toContain(
      'rollout: @switch(strategy) | "immediate" => { force?: bool = false } | "canary" => { weightPct: int[5..95], bakeMinutes: int[1..120] }',
    );

    const multi = toLeanSignature(schema, { multiline: true });
    expect(multi).toContain('rollout: @switch(strategy)\n');
    expect(multi).toContain('| "immediate" => {');
    expect(multi).toContain('| "canary" => {');
    expect(multi).toContain('weightPct: int[5..95]');
  });

  it('renders @rule comments, strict tag, primitive allOf, object allOf, and recursive refs', () => {
    const schema = z
      .strictObject({
        corpEmail: z.email().regex(/@acme\.com$/),
        note: z.string().describe('Ignored when descriptions off'),
      })
      .meta({ rule: 'corpEmail must match tenant' });

    const withAll = toLeanSignature(schema, {
      multiline: true,
      showStrict: true,
      includeDescriptions: false,
    });
    expect(withAll).toContain('/* strict */');
    expect(withAll).toContain('corpEmail: str<email,/@acme\\.com$/>');
    expect(withAll).toContain('// @rule: corpEmail must match tenant');
    expect(withAll).not.toContain('Ignored when descriptions off');

    const noRules = toLeanSignature(schema, { includeRules: false });
    expect(noRules).not.toContain('@rule');

    type Node = { val: string; next?: Node };
    const NodeSchema: z.ZodType<Node> = z.lazy(() =>
      z.object({ val: z.string(), next: NodeSchema.optional() }),
    );
    const recSig = toLeanSignature(z.object({ root: NodeSchema }));
    expect(recSig).toContain('type __schema0 = { val: str, next?: __schema0 }');
    expect(recSig).toContain('{ root: __schema0 }');

    const allOfSig = toAgentSignature({
      allOf: [
        { type: 'object', properties: { a: { type: 'string' } }, required: ['a'] },
        { type: 'object', properties: { b: { type: 'boolean' } }, required: ['b'] },
      ],
    });
    expect(allOfSig).toBe('{ a: str, b: bool }');
  });

  it('handles edge JSON Schema shapes (const, null, untyped, empty object, union arrays, step-only num, Record<str, any>)', () => {
    expect(toAgentSignature({ not: {} })).toBe('never');
    expect(toAgentSignature({ const: 'fixed' })).toBe('"fixed"');
    expect(toAgentSignature({ type: 'null' })).toBe('null');
    expect(toAgentSignature({})).toBe('any');
    expect(toAgentSignature({ properties: { x: { type: 'string' } }, required: ['x'] })).toBe(
      '{ x: str }',
    );
    expect(toAgentSignature({ prefixItems: [{ type: 'string' }, { type: 'boolean' }] })).toBe(
      '[str, bool]',
    );
    expect(toAgentSignature({ type: 'object', properties: {} })).toBe('{}');
    expect(toAgentSignature({ type: 'object' })).toBe('Record<str, any>');
    expect(toAgentSignature({ type: 'number', multipleOf: 0.5 })).toBe('num(%0.5)');
    expect(
      toLeanSignature(z.object({ min: z.int().min(1), max: z.int().max(5), pos: z.number().positive() })),
    ).toBe('{ min: int≥1, max: int≤5, pos: num>0 }');
    expect(toAgentSignature({ type: 'number', exclusiveMaximum: 1 })).toBe('num<1');
    expect(toAgentSignature({ type: 'integer', minimum: 0, maximum: 100 })).toBe('int[0..100]');
    expect(
      toAgentSignature({
        type: 'array',
        items: { anyOf: [{ type: 'string' }, { type: 'number' }] },
        minItems: 2,
        maxItems: 2,
      }),
    ).toBe('(str | num)[2 items]');
    expect(
      toAgentSignature({
        definitions: { A: { type: 'string' } },
        $ref: '#/definitions/A',
      }),
    ).toBe('str');
  });
});

describe('signatureLegend: only the notations a signature uses', () => {
  const fixtures = (
    JSON.parse(readFileSync(new URL('../fixtures/parity-cases.json', import.meta.url), 'utf8')) as {
      name: string;
      input: Record<string, unknown>;
    }[]
  ).map(({ name, input }) => [name, input] as const);
  const object = (properties: Record<string, unknown>, extra: Record<string, unknown> = {}) => ({
    type: 'object',
    properties,
    required: Object.keys(properties),
    ...extra,
  });
  const big = { type: 'object', properties: { x: { type: 'string' }, y: { type: 'boolean' } }, required: ['x', 'y'] };

  it('reports exactly the notations a schema needs', () => {
    const cases: [string, Record<string, unknown>, Parameters<typeof renderSignature>[1], SignatureNotation[]][] = [
      ['a required plain field', object({ a: { type: 'string' } }), {}, []],
      ['an optional field', { type: 'object', properties: { a: { type: 'string' } } }, {}, ['optional']],
      ['a default', { type: 'object', properties: { a: { type: 'string', default: 'x' } } }, {}, ['optional', 'default']],
      ['a format', { type: 'string', format: 'email' }, {}, ['format']],
      ['a length', { type: 'string', maxLength: 3 }, {}, ['stringTags']],
      ['a regex', { type: 'string', pattern: '^a$' }, {}, ['stringTags']],
      ['a range', { type: 'integer', minimum: 1 }, {}, ['range']],
      ['an array', { type: 'array', items: { type: 'string' } }, {}, ['array']],
      ['choices', { enum: ['a', 'b'] }, {}, ['choices']],
      ['one literal', { enum: ['a'] }, {}, []],
      ['a nullable type', { type: ['string', 'null'] }, {}, ['choices']],
      [
        'a tagged union',
        { oneOf: [object({ k: { const: 'a' } }), object({ k: { const: 'b' }, n: { type: 'boolean' } })] },
        {},
        ['switch'],
      ],
      [
        'a shared shape',
        { ...object({ p: { $ref: '#/$defs/S' }, q: { $ref: '#/$defs/S' } }), $defs: { S: big } },
        {},
        ['declaration'],
      ],
      ['a rule', object({ a: { type: 'string' } }, { minProperties: 1 }), {}, ['rule']],
      ['a multiline rule', object({ a: { type: 'string' } }, { minProperties: 1 }), { multiline: true }, ['lineRule']],
      ['a note', { type: 'string', description: 'd' }, {}, ['description']],
      ['a field note', object({ a: { type: 'string', description: 'd' } }), {}, ['description']],
      ['a multiline field note', object({ a: { type: 'string', description: 'd' } }), { multiline: true }, ['lineDescription']],
      ['a strict object', object({ a: { type: 'string' } }, { additionalProperties: false }), { showStrict: true }, ['strict']],
      ['a strict object unmarked', object({ a: { type: 'string' } }, { additionalProperties: false }), {}, []],
    ];
    for (const [label, schema, options, expected] of cases) {
      expect(renderSignature(schema, options).notations, label).toEqual(expected);
    }
  });

  it('explains every notation once, in legend order, and the published legend is the single-line set', () => {
    const entries = SIGNATURE_LEGEND.split(' · ');
    expect(signatureLegend()).toBe(SIGNATURE_LEGEND);
    for (const [, schema] of fixtures) {
      const { notations } = renderSignature(schema);
      const legend = signatureLegend(notations).split(' · ').filter(Boolean);
      // A single-line signature's legend is a subsequence of the published one.
      let at = -1;
      for (const entry of legend) {
        const index = entries.indexOf(entry);
        expect(index, entry).toBeGreaterThan(at);
        at = index;
      }
      expect(new Set(legend).size).toBe(legend.length);
    }
    expect(signatureLegend([])).toBe('');
  });

  it('names the comment form a multiline signature uses', () => {
    const schema = {
      type: 'object',
      description: 'Root note.',
      properties: { a: { type: 'string', description: 'Field note.' } },
      additionalProperties: false,
    };
    const parts = renderSignature(schema, { multiline: true, showStrict: true });
    const legend = signatureLegend(parts.notations);
    expect(parts.body).toContain('// Field note.');
    expect(parts.body).toContain('/* Root note. */');
    expect(legend).toContain('// or /* */ description');
    expect(legend).toContain('/* strict */');
    expect(signatureLegend(renderSignature(schema, { multiline: true, includeDescriptions: false }).notations)).toBe(
      signatureLegend(['optional']),
    );
  });

  it('matches the Rust crate legend', () => {
    const rust = readFileSync(new URL('../rust/src/lib.rs', import.meta.url), 'utf8');
    const literal = /pub const SIGNATURE_LEGEND: &str = ("(?:[^"\\]|\\.)*");/.exec(rust)?.[1];
    expect(literal).toBeDefined();
    expect(JSON.parse(literal!)).toBe(SIGNATURE_LEGEND);
  });
});

describe('each shape spelled once', () => {
  // A rule grammar like an ast-grep rule: recursive, so always declared once by name.
  const point = (note?: string) => ({
    type: 'object',
    properties: {
      line: { type: 'integer', minimum: 1 },
      column: { type: 'integer', minimum: 1, ...(note ? { description: note } : {}) },
    },
    required: ['line'],
  });
  const rule = {
    type: 'object',
    properties: {
      kind: { type: 'string' },
      has: { $ref: '#/$defs/R' },
      field: { type: 'string' },
      stopBy: { anyOf: [{ enum: ['neighbor', 'end'] }, { $ref: '#/$defs/R' }] },
    },
  };
  const count = (text: string, part: string) => text.split(part).length - 1;

  it('names a declared shape an allOf extends and spells only what it adds', () => {
    const schema = {
      type: 'object',
      properties: {
        rule: {
          description: 'The rule.',
          allOf: [
            { $ref: '#/$defs/R' },
            { type: 'object', properties: { field: { not: {} }, stopBy: { description: 'Not here.', not: {} } } },
          ],
        },
        rules: { type: 'array', items: { allOf: [{ $ref: '#/$defs/R' }, { type: 'object', properties: { field: { not: {} } } }] } },
      },
      required: ['rule'],
      $defs: { R: rule },
    };
    for (const multiline of [false, true]) {
      const { declarations, body, notations } = renderSignature(schema, { multiline });
      const signature = [...declarations, body].join('\n');
      expect(declarations).toHaveLength(1);
      // R's own fields once, in its declaration; the use adds only the forbidden keys.
      expect(count(signature, 'kind?: str')).toBe(1);
      expect(body).toMatch(/rule: R & \{/);
      expect(body).toContain('field?: never');
      expect(body).toContain('Not here.');
      expect(body).toContain('The rule.');
      // An intersection item is wrapped, so its size never reads as the last member's.
      expect(body).toMatch(/rules\?: \(R & \{[\s\S]*\}\)\[\]/);
      expect(notations).toContain('intersection');
    }
  });

  it('declares equal $defs entries once, under one name every use refers to', () => {
    const schema = {
      type: 'object',
      properties: {
        start: { $ref: '#/$defs/A' },
        end: { $ref: '#/$defs/B' },
        list: { $ref: '#/$defs/L1' },
        tail: { $ref: '#/$defs/L2' },
      },
      $defs: {
        A: point(),
        B: point(),
        // Recursive and equal: the same shape under two names.
        L1: { type: 'object', properties: { value: { type: 'string' }, next: { $ref: '#/$defs/L1' } } },
        L2: { type: 'object', properties: { value: { type: 'string' }, next: { $ref: '#/$defs/L2' } } },
      },
    };
    const { declarations, body } = renderSignature(schema, { multiline: true });
    expect(declarations.map((line) => line.split(' = ')[0])).toEqual(['type A', 'type L1']);
    expect(body).toContain('start?: A');
    expect(body).toContain('end?: A');
    expect(body).toContain('list?: L1');
    expect(body).toContain('tail?: L1');
    expect(declarations.join('\n')).toContain('next?: L1');
    expect(declarations.join('\n')).not.toContain('L2');
  });

  it('refers to a declared shape where an inline copy of it stands, and states its note once', () => {
    const shape = { ...point(), description: 'A source point.' };
    const schema = {
      type: 'object',
      properties: { at: { $ref: '#/$defs/P' }, from: { ...shape }, to: { anyOf: [{ ...shape }, { type: 'null' }] } },
      $defs: { P: shape },
    };
    const { declarations, body } = renderSignature(schema, { multiline: true });
    expect(declarations).toEqual([
      'type P = {\n  line: int≥1\n  column?: int≥1\n} /* A source point. */',
    ]);
    expect(body).toContain('at?: P');
    expect(body).toContain('from?: P\n');
    expect(body).toContain('to?: P | null');
    expect(count([...declarations, body].join('\n'), 'A source point.')).toBe(1);
  });

  it('keeps shapes apart when a note tells them apart', () => {
    const schema = {
      type: 'object',
      properties: {
        a: { $ref: '#/$defs/A' },
        b: { $ref: '#/$defs/A' },
        c: { $ref: '#/$defs/B' },
        d: { $ref: '#/$defs/B' },
      },
      $defs: { A: point(), B: point('Omit: the whole line.') },
    };
    const { declarations } = renderSignature(schema, { multiline: true });
    expect(declarations).toHaveLength(2);
    expect(declarations.join('\n')).toContain('Omit: the whole line.');
  });
});

describe('facts a signature keeps', () => {
  it('keeps each tagged variant\'s note and the variant an omitted key selects', () => {
    const variant = (tag: string, note: string, extra: Record<string, unknown> = {}) => ({
      type: 'object',
      description: note,
      properties: { by: { enum: [tag], description: `${tag}: the tag's note.`, ...extra }, order: { enum: ['asc', 'desc'] } },
      ...(extra.default === undefined ? { required: ['by'] } : {}),
    });
    const schema = {
      anyOf: [variant('path', 'Sort by name.', { default: 'path' }), variant('bytes', 'Sort by size.')],
    };
    for (const multiline of [false, true]) {
      const { body, notations } = renderSignature(schema, { multiline });
      expect(body).toContain('@switch(by = "path")');
      expect(body).toContain('/* Sort by name. */');
      expect(body).toContain('/* Sort by size. */');
      expect(body).toContain('"bytes" /* bytes: the tag\'s note. */ =>');
      expect(notations).toContain('default');
    }
    // Every variant requires its key: none is selected by omission.
    const required = { anyOf: [variant('path', 'a'), variant('bytes', 'b')] };
    expect(renderSignature(required).body).toMatch(/^@switch\(by\) \|/);
    expect(renderSignature(required).notations).not.toContain('default');
  });

  it('writes only the bound sides a schema states, never an open -inf, inf or 0', () => {
    // A published schema may leave out a bound its validator keeps (a floor of 0 or 1):
    // the signature then says nothing for that side.
    const sides = [
      [{ type: 'integer', maximum: 100 }, 'int≤100'],
      [{ type: 'integer', minimum: 1 }, 'int≥1'],
      [{ type: 'number', exclusiveMinimum: 0 }, 'num>0'],
      [{ type: 'string', maxLength: 64 }, 'str<len:≤64>'],
      [{ type: 'string', minLength: 1 }, 'str<len:≥1>'],
      [{ type: 'array', items: { type: 'string' }, maxItems: 50 }, 'str[≤50 items]'],
      [{ type: 'array', items: { type: 'string' }, minItems: 1 }, 'str[≥1 items]'],
    ] as const;
    for (const [schema, expected] of sides) {
      const written = toAgentSignature(schema);
      expect(written).toBe(expected);
      expect(written).not.toMatch(/inf|\*|[[(:]0\.\./);
    }
  });

  it('names the unit of a list size, so it never reads as a text length or a number range', () => {
    const sized = (items: Record<string, unknown>) =>
      toAgentSignature({ type: 'array', items, minItems: 1, maxItems: 5 });
    expect(sized({ type: 'integer' })).toBe('int[1..5 items]');
    expect(sized({ type: 'integer', minimum: 0 })).toBe('int≥0[1..5 items]');
    expect(sized({ type: 'integer', minimum: 0, maximum: 9 })).toBe('int[0..9][1..5 items]');
    expect(toAgentSignature({ type: 'integer', minimum: 1, maximum: 5 })).toBe('int[1..5]');
    expect(toAgentSignature({ type: 'array', items: { type: 'number' } })).toBe('num[]');
    expect(toAgentSignature({ type: 'array', items: { type: 'string' }, minItems: 1, maxItems: 1 })).toBe('str[1 item]');
  });

  it('declares a repeated shape only where its name makes the signature shorter', () => {
    const using = (shape: Record<string, unknown>, uses: number, name = '0') => ({
      type: 'object',
      properties: Object.fromEntries(
        Array.from({ length: uses }, (_, i) => [`f${i}`, { $ref: `#/$defs/${name}` }]),
      ),
      $defs: { [name]: shape },
    });
    const range = { type: 'object', properties: { min: { type: 'integer' }, max: { type: 'integer' } } };
    // A scalar or a list of scalars is its own clearest name, however often it is used.
    const terms = { type: 'array', items: { type: 'string', maxLength: 200 }, maxItems: 100 };
    expect(toAgentSignature(using(terms, 9))).not.toContain('type ');
    for (const uses of [1, 2, 3, 6, 20]) {
      const schema = using(range, uses);
      const inline = 'min?: int, max?: int';
      const { declarations, body } = renderSignature(schema);
      const written = [...declarations, body].join('\n');
      const spelledOut = body.replaceAll('MinMax', `{ ${inline} }`);
      expect(written.length).toBeLessThanOrEqual(spelledOut.length);
      expect(spelledOut.split(inline)).toHaveLength(uses + 1);
    }
  });

  it('keeps the note and default of a shared type, written inline or declared, over any length of reference', () => {
    const page = { type: 'string', description: 'Public HTTPS page.', default: 'https://example.com' };
    const span = {
      type: 'object',
      properties: { startLine: { type: 'integer' }, endLine: { type: 'integer' }, column: { type: 'integer' } },
      description: 'Inclusive.',
    };
    const schema = {
      type: 'object',
      properties: {
        once: { $ref: '#/$defs/alias' },
        own: { $ref: '#/$defs/page', description: 'Its own note.' },
        ...Object.fromEntries(['a', 'b', 'c', 'd'].map((key) => [key, { $ref: '#/$defs/Span' }])),
      },
      required: ['own', 'a'],
      $defs: { page, alias: { $ref: '#/$defs/page' }, Span: span },
    };
    for (const multiline of [false, true]) {
      const { declarations, body } = renderSignature(schema, { multiline });
      const note = (text: string) => (multiline ? `// ${text}` : `/* ${text} */`);
      expect(body).toContain(`once?: str = "https://example.com" ${note('Public HTTPS page.')}`);
      expect(body).toContain(`own: str = "https://example.com" ${note('Its own note.')}`);
      // A declared shape states its note once, at its declaration.
      expect(declarations.join('\n').split('Inclusive.')).toHaveLength(2);
      expect(body).not.toContain('Inclusive.');
    }
  });

  it('loses no field, constraint or grouping of a composed schema', () => {
    const str = { type: 'string' };
    const int = { type: 'integer' };
    const a = { type: 'object', properties: { a: str }, required: ['a'] };
    const b = { type: 'object', properties: { b: int }, required: ['b'] };
    const either = [{ required: ['path'] }, { required: ['content', 'parser'] }];
    const fields = { type: 'object', properties: { path: str, content: str, parser: str } };
    const cases: Array<[Record<string, unknown>, string]> = [
      // Fields beside a union hold whichever branch does.
      [{ ...fields, oneOf: either }, '{ path?: str, content?: str, parser?: str, /* @rule: needs exactly one of: path | content + parser */ }'],
      [{ ...fields, anyOf: either }, '{ path?: str, content?: str, parser?: str, /* @rule: needs at least one of: path | content + parser */ }'],
      [{ type: 'object', properties: { id: str }, required: ['id'], anyOf: [a, b] }, '{ id: str } & ({ a: str } | { b: int })'],
      [{ allOf: [a, { anyOf: [a, b] }] }, '({ a: str } | { b: int }) & { a: str }'],
      [{ ...a, allOf: [b] }, '{ b: int, a: str }'],
      [{ allOf: [{ ...a, minProperties: 1 }, b] }, '{ a: str, b: int, /* @rule: at least 1 key */ }'],
      // Parts that constrain one scalar, the strictest bound of each kind.
      [{ allOf: [{ ...str, minLength: 1 }, { pattern: '^[a-z]+$' }] }, 'str</^[a-z]+$/,len:≥1>'],
      [{ allOf: [{ ...int, minimum: 1, maximum: 9 }, { minimum: 3 }, { maximum: 20 }] }, 'int[3..9]'],
      [{ allOf: [str, { enum: ['x', 'y'] }] }, '"x" | "y"'],
      // `A | B[]` is a list of B alone.
      [{ type: 'array', items: { anyOf: [a, b] } }, '({ a: str } | { b: int })[]'],
      [{ type: 'array', items: { type: 'object', properties: { k: { enum: ['x', 'y'] } } } }, '{ k?: "x" | "y" }[]'],
      [{ type: 'array', items: { enum: ['a | b'] } }, '"a | b"[]'],
      // Draft-07 tuples, closed lists and closed objects.
      [{ type: 'array', items: [str, int] }, '[str, int]'],
      [{ type: 'array', items: [str], additionalItems: { enum: ['x', 'y'] } }, '[str, ...("x" | "y")[]]'],
      [{ type: 'array', items: false }, '[]'],
      [{ type: 'object', additionalProperties: false }, '{}'],
      [{ type: 'object' }, 'Record<str, any>'],
      // `>`, `|` or a quote inside a pattern, a note or a literal is text, not structure.
      [{ type: 'array', items: { anyOf: [{ ...str, pattern: '>=' }, { type: 'null' }] } }, '(str</>=/> | null)[]'],
      [{ type: 'array', items: { ...str, pattern: 'a|b' } }, 'str</a|b/>[]'],
      [{ type: 'array', items: { anyOf: [{ ...str, description: 'a " quote' }, int] } }, '(str /* a " quote */ | int)[]'],
      // What the composed node itself requires, counts and closes.
      [{ allOf: [{ type: 'object', properties: { a: str } }], required: ['a'], minProperties: 1 }, '{ a: str, /* @rule: at least 1 key */ }'],
      [{ allOf: [{ type: 'object', properties: { a: str } }], required: ['b'] }, '{ a?: str, b: any }'],
      // One field stated by two parts keeps both statements.
      [{ allOf: [{ type: 'object', properties: { id: str } }, { properties: { id: { minLength: 5 } } }] }, '{ id?: str<len:≥5> }'],
      // No value is possible.
      [{ type: 'object', properties: { x: false, y: { not: {} }, z: true } }, '{ x?: never, y?: never, z?: any }'],
      // The stricter of an inclusive and an exclusive bound.
      [{ allOf: [{ type: 'number', exclusiveMinimum: 10 }, { type: 'number', minimum: 0 }] }, 'num>10'],
      [{ type: 'number', minimum: 0, exclusiveMinimum: 10 }, 'num>10'],
      [{ type: 'number', minimum: 10, exclusiveMinimum: 0, maximum: 20, exclusiveMaximum: 20 }, 'num[10..20)'],
      // A default on a key the variant requires selects nothing when the key is left out.
      [
        {
          oneOf: [
            { type: 'object', properties: { op: { const: 'a', default: 'a' } }, required: ['op'] },
            { type: 'object', properties: { op: { const: 'b' } } },
          ],
        },
        '@switch(op = "b") | "a" => {} | "b" => {}',
      ],
      // A default does not make a required field optional.
      [{ type: 'object', properties: { a: { ...str, default: 'x' } }, required: ['a'] }, '{ a: str = "x" }'],
    ];
    for (const [schema, expected] of cases) expect(toAgentSignature(schema)).toBe(expected);
    expect(toAgentSignature({ allOf: [a], additionalProperties: false }, { showStrict: true })).toBe('{ a: str } /* strict */');

    // A tagged variant keeps its rules, key counts (the tag aside) and strictness.
    const variant = (tag: string, more: object) => ({
      type: 'object',
      properties: { kind: { const: tag }, x: str, y: str },
      required: ['kind'],
      additionalProperties: false,
      ...more,
    });
    expect(
      toAgentSignature(
        { oneOf: [variant('a', { minProperties: 2, rule: 'x before y' }), variant('b', {})] },
        { showStrict: true },
      ),
    ).toBe(
      '@switch(kind) | "a" => { x?: str, y?: str, /* @rule: x before y */, /* @rule: at least 1 key */ } /* strict */ | "b" => { x?: str, y?: str } /* strict */',
    );
  });

  it('names a shape whose key is no identifier after what it holds, then after its first field', () => {
    const span = (type: string) => ({
      type: 'object',
      properties: { from: { type: 'string', format: type }, to: { type: 'string', format: type } },
    });
    const parsers = { enum: ['typescript', 'javascript', 'python', 'rust', 'go', 'java'] };
    const fields = (ref: string, ...names: string[]) =>
      Object.fromEntries(names.map((name) => [name, { $ref: `#/$defs/${ref}` }]));
    const { declarations } = renderSignature({
      type: 'object',
      properties: {
        ...fields('0', 'createdAt', 'updatedAt', 'closedAt', 'mergedAt'),
        ...fields('1', 'birthday', 'holiday', 'workday', 'payday'),
        ...fields('2', 'parser', 'fallbackParser', 'embeddedParser'),
      },
      $defs: { '0': span('date-time'), '1': span('date'), '2': parsers },
    });
    expect(declarations.map((line) => line.split(' = ')[0])).toEqual([
      'type FromTo',
      'type Birthday',
      'type Parser',
    ]);
  });

  it('reads a key schema without a type as a string key', () => {
    expect(
      toAgentSignature({ type: 'object', propertyNames: { maxLength: 64 }, additionalProperties: { type: 'boolean' } }),
    ).toBe('Record<str<len:≤64>, bool>');
    expect(toAgentSignature({ type: 'object', propertyNames: {}, additionalProperties: { type: 'boolean' } })).toBe(
      'Record<str, bool>',
    );
    expect(
      toAgentSignature({ type: 'object', propertyNames: { enum: ['a', 'b'] }, additionalProperties: { type: 'boolean' } }),
    ).toBe('Record<"a" | "b", bool>');
  });
});
