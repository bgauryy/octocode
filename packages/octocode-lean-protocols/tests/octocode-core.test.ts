import { describe, expect, it } from 'vitest';
import { TOOL_DEFINITIONS } from '@octocodeai/octocode-core/mcp';
import { TOOL_NAMES } from '@octocodeai/octocode-core/schema';
import { toLeanSchema } from '../src/index.js';

describe('@octocodeai/octocode-core actual tool schemas (every tool core names)', () => {
  const entries = Object.entries(TOOL_DEFINITIONS);

  it('defines a schema for exactly the tools core names', () => {
    expect(entries.map(([name]) => name).sort()).toEqual(Object.values(TOOL_NAMES).sort());
  });

  it('compiles every octocode-core tool and never expands lean JSON or the signature', () => {
    expect(entries.length).toBeGreaterThan(0);

    let totalRaw = 0;
    let totalJson = 0;
    let totalSig = 0;
    let totalSigNoDesc = 0;

    for (const [name, tool] of entries) {
      const res = toLeanSchema(tool.schema, { json: { shortenDefNames: true } });
      const noDesc = toLeanSchema(tool.schema, { signature: { includeDescriptions: false } });

      // Zero regression invariant: every output must be strictly smaller than raw Zod 4 JSON Schema
      expect(res.stats.jsonBytes, name).toBeLessThan(res.stats.rawBytes);
      expect(res.stats.signatureBytes, name).toBeLessThan(res.stats.rawBytes);
      expect(noDesc.stats.signatureBytes, name).toBeLessThan(res.stats.signatureBytes);

      totalRaw += res.stats.rawBytes;
      totalJson += res.stats.jsonBytes;
      totalSig += res.stats.signatureBytes;
      totalSigNoDesc += noDesc.stats.signatureBytes;
    }

    const jsonPct = ((totalRaw - totalJson) / totalRaw) * 100;
    const sigPct = ((totalRaw - totalSig) / totalRaw) * 100;
    const sigNoDescPct = ((totalRaw - totalSigNoDesc) / totalRaw) * 100;

    // Aggregate byte-saving floors across every real production schema
    expect(jsonPct).toBeGreaterThan(8);
    expect(sigPct).toBeGreaterThan(50);
    expect(sigNoDescPct).toBeGreaterThan(72);
  });

  it('produces valid OpenAI CFG-safe strict schemas for every tool', () => {
    for (const [, tool] of entries) {
      const strict = toLeanSchema(tool.schema, { json: { mode: 'strict' } });
      expect(strict.json).toBeTypeOf('object');
      if (strict.json.properties) {
        expect(strict.json.additionalProperties).toBe(false);
        expect(Array.isArray(strict.json.required)).toBe(true);
      }
    }
  });
});
