import { describe, expect, it } from 'vitest';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { simplifyJsonSchema } from '../src/simplify.js';
import type { JsonSchemaNode, SimplifyOptions } from '../src/types.js';

interface ParityCase {
  name: string;
  options: SimplifyOptions;
  input: JsonSchemaNode;
}

const here = dirname(fileURLToPath(import.meta.url));
const fixturePath = resolve(here, '../fixtures/parity-cases.json');
const cases = JSON.parse(readFileSync(fixturePath, 'utf8')) as ParityCase[];

describe('cross-language TS ↔ Rust parity', () => {
  // No time limit of its own: it waits for a machine-wide build slot, then compiles Rust.
  it(`produces byte-for-byte identical Lean JSON Schema across all ${cases.length} edge-case fixtures`, { timeout: 0 }, () => {
    const tsOutputs: Record<string, JsonSchemaNode> = {};
    for (const c of cases) {
      tsOutputs[c.name] = simplifyJsonSchema(c.input, c.options);
    }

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
    const rustStdout = execFileSync(exampleBin, [fixturePath], {
      encoding: 'utf8',
    });
    const rustOutputs = JSON.parse(rustStdout) as Record<string, JsonSchemaNode>;

    expect(Object.keys(rustOutputs).sort()).toEqual(Object.keys(tsOutputs).sort());

    for (const c of cases) {
      const tsJson = JSON.stringify(tsOutputs[c.name]);
      const rustJson = JSON.stringify(rustOutputs[c.name]);
      expect(rustJson, `parity mismatch on case "${c.name}" (rust vs ts)`).toBe(tsJson);
    }
  });
});
