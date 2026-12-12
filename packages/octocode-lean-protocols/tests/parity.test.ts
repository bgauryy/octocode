import { describe, expect, it } from 'vitest';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { z } from 'zod';
import { TOOL_DEFINITIONS } from '@octocodeai/octocode-core/mcp';
import { fullSchema, matrix } from './zod4-fixture.js';
import { reductionPct } from '../src/runtime.js';
import { toAgentSignature } from '../src/signature.js';
import { zodBuiltinPatterns } from '../src/zod4.js';
import { simplifyJsonSchema, stripStrictNulls } from '../src/simplify.js';
import type { JsonSchemaNode, SignatureOptions, SimplifyOptions } from '../src/types.js';

interface ParityCase {
  name: string;
  options: SimplifyOptions;
  input: JsonSchemaNode;
  signature?: SignatureOptions;
  payloads?: unknown[];
}

const here = dirname(fileURLToPath(import.meta.url));
const fixturePath = resolve(here, '../fixtures/parity-cases.json');
const cases = JSON.parse(readFileSync(fixturePath, 'utf8')) as ParityCase[];

const profiles: Array<Pick<ParityCase, 'options' | 'signature'>> = [
  { options: {} },
  { options: { mode: 'strict' }, signature: { multiline: true, showStrict: true } },
  {
    options: { foldBoundsIntoDescription: false, preserveStrict: true },
    signature: { includeDescriptions: false },
  },
  {
    options: { shortenDefNames: true, flattenDiscriminatedUnions: true },
    signature: { includeRules: false },
  },
  {
    options: { mode: 'preserve' },
    signature: { multiline: true, includeDescriptions: false, includeRules: false },
  },
];
const schemas: Record<string, z.ZodType> = { ...matrix, fullSchema };
for (const [key, schema] of Object.entries(matrix)) {
  schemas[`nested/${key}`] = z.object({
    [key]: schema.optional(),
    nullableValue: schema.nullable().describe('Nested value'),
    listOfValues: z.array(schema).optional(),
    pair: z.tuple([schema.optional()]),
  });
}
for (const [key, tool] of Object.entries(TOOL_DEFINITIONS)) schemas[`tool/${key}`] = tool.schema;
for (const [key, schema] of Object.entries(schemas)) {
  for (const target of ['draft-07', 'draft-2020-12'] as const) {
    for (const io of ['input', 'output'] as const) {
      const input = z.toJSONSchema(schema, { target, io, unrepresentable: 'any' });
      for (const [i, profile] of profiles.entries()) {
        cases.push({ name: `${key}/${target}/${io}/${i}`, input, ...profile });
      }
    }
  }
}

describe('cross-language TS ↔ Rust parity', () => {
  it('pins the exact Zod pattern table used by the Rust crate', () => {
    const snapshot = readFileSync(resolve(here, '../rust/src/zod-patterns.json'), 'utf8');
    expect(JSON.parse(snapshot)).toEqual(Object.fromEntries(zodBuiltinPatterns()));
  });

  it(`agrees on JSON, signatures and UTF-8 sizes across ${cases.length} projections`, { timeout: 0 }, () => {
    // Run the Rust parity_dump example binary and compare its JSON output directly against TypeScript.
    const rustManifest = resolve(here, '../rust/Cargo.toml');
    const buildSlot = resolve(here, '../../octocode-native/scripts/build-slot.cjs');

    // Build the tiny parity-dump example binary offline if needed, then execute it
    execFileSync(
      process.execPath,
      [
        buildSlot,
        '--',
        'cargo',
        'build',
        '--manifest-path',
        rustManifest,
        '--offline',
        '--example',
        'parity_dump',
      ],
      {
        stdio: 'pipe',
        env: { ...process.env, OCTOCODE_LANE: 'lean-parity' },
      },
    );

    const exampleBin = resolve(here, '../rust/target/debug/examples/parity_dump');
    // Serialize one profile at a time to keep the process buffers small.
    for (const profile of [undefined, ...profiles.map((p) => p.options)]) {
      const batch = cases.filter((c) =>
        profile ? c.options === profile : !profiles.some((p) => p.options === c.options),
      );
      const rustStdout = execFileSync(exampleBin, ['-'], {
        input: JSON.stringify(batch),
        encoding: 'utf8',
        maxBuffer: 32 * 1024 * 1024,
      });
      const outputs = JSON.parse(rustStdout) as Record<
        string,
        { json: string; signature: string; bytes: number[]; reductions: number[]; normalized: unknown[] }
      >;
      expect(Object.keys(outputs)).toEqual(batch.map((c) => c.name));
      for (const c of batch) {
        const actual = outputs[c.name]!;
        const json = JSON.stringify(simplifyJsonSchema(c.input, c.options));
        const signature = toAgentSignature(c.input, c.signature);
        expect(actual.json, c.name).toBe(json);
        expect(actual.normalized, c.name).toEqual(
          (c.payloads ?? []).map((payload) => stripStrictNulls(c.input, payload)),
        );
        expect(actual.signature, c.name).toBe(signature);
        const rawBytes = Buffer.byteLength(JSON.stringify(c.input));
        expect(actual.reductions, c.name).toEqual(
          [json, signature].map((text) => reductionPct(rawBytes, Buffer.byteLength(text))),
        );
        expect(actual.bytes, c.name).toEqual(
          [JSON.stringify(c.input), json, signature].map((t) => Buffer.byteLength(t)),
        );
      }
    }
  });
});
