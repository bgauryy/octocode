import { describe, expect, it } from 'vitest';
import { Ajv2020 } from 'ajv/dist/2020.js';
import { graphQuery } from '../graph-query.ts';
import { graphDetector } from '../fields.ts';
import { published } from './support.ts';

const accepts = new Ajv2020({ strict: false }).compile(published('graphQuery'));

describe('graphQuery issues', () => {
  it('is a public operation with the detector, entry, baseline and tier filters', () => {
    const row = {
      operation: 'issues',
      detectors: [...graphDetector.options],
      entries: ['src/main.ts'],
      baseline: '20261025-baseline',
      minScore: 0.5,
      minTier: 60,
    };
    expect(graphQuery.schema.safeParse(row).success).toBe(true);
    expect(accepts({ queries: [row] })).toBe(true);
    expect(graphQuery.schema.parse({ operation: 'issues' })).toMatchObject({
      minTier: 90,
      limit: 50,
    });
  });

  it('refuses unknown detectors and tiers instead of ignoring them', () => {
    for (const row of [
      { operation: 'issues', detectors: ['typo'] },
      { operation: 'issues', minTier: 75 },
      { operation: 'issues', minScore: 2 },
    ]) {
      expect(graphQuery.schema.safeParse(row).success).toBe(false);
    }
  });
});

describe('graphQuery stats view', () => {
  it('defaults to summary, admits details, and belongs to stats alone', () => {
    expect(graphQuery.schema.parse({ operation: 'stats' })).toMatchObject({
      view: 'summary',
    });
    const details = { operation: 'stats', view: 'details' };
    expect(graphQuery.schema.parse(details)).toMatchObject(details);
    expect(accepts({ queries: [details] })).toBe(true);
    for (const row of [
      { operation: 'stats', view: 'files' },
      { operation: 'find', view: 'details' },
      { operation: 'callers', target: 'src/a.ts', view: 'summary' },
    ]) {
      expect(graphQuery.schema.safeParse(row).success, row.operation).toBe(
        false
      );
    }
  });
});
