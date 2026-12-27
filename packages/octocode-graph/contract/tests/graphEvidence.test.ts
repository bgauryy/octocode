import { describe, expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope } from './support.ts';

describe('graph evidence qualifiers', () => {
  it('retains and validates analysis freshness and applied call confidence', () => {
    const schema = directToolOutputSchema('graphQuery');
    const data = {
      graph: {
        id: 'snapshot',
        root: '/workspace',
        createdAt: '2026-10-25T00:00:00Z',
      },
      freshness: { fresh: false, analysisCurrent: false },
      confidence: 'high',
      callConfidence: 'high',
      analysisCurrent: false,
    };
    expect(schema.parse(envelope(data))).toMatchObject(envelope(data));
    for (const invalid of [
      { freshness: { ...data.freshness, analysisCurrent: 'yes' } },
      { confidence: 'certain' },
      { callConfidence: 'certain' },
      { analysisCurrent: 'yes' },
    ])
      expect(schema.safeParse(envelope({ ...data, ...invalid })).success).toBe(
        false
      );
  });

  it('names a directory target and places a symbol row by path, symbolName and line', () => {
    const schema = directToolOutputSchema('graphQuery');
    const data = {
      graph: { id: 's', root: '/w', createdAt: '2026-10-25T00:00:00Z' },
      operation: 'dependents',
      target: { id: 'src/config', kind: 'directory' },
      rows: [
        {
          id: 'src/a.ts#run',
          kind: 'function',
          symbolName: 'run',
          path: 'src/a.ts',
          line: 3,
        },
      ],
    };
    expect(schema.safeParse(envelope(data)).success).toBe(true);
    expect(
      schema.safeParse(envelope({ ...data, target: { id: 'src', kind: 3 } }))
        .success
    ).toBe(false);
  });
});

it('keeps the map seeds and path evidence typed even when the operation is implicit', () => {
  const schema = directToolOutputSchema('graphQuery');
  const graph = { id: 'snapshot' };
  const origin = { id: 'src/main.ts' };
  const hop = {
    id: 'src/lib.ts',
    edge: 'imports',
    via: 'static-import',
    edgeLine: 1,
    confidence: 'high',
  };
  const path = (end: Record<string, unknown>) =>
    envelope({ graph, found: true, hops: [origin, end] });
  const map = (around: unknown[]) => envelope({ graph, around });
  expect(schema.parse(path(hop))).toEqual(path(hop));
  expect(schema.parse(map([origin.id]))).toEqual(map([origin.id]));
  expect(schema.safeParse(map([false])).success).toBe(false);
  for (const invalid of [
    { edge: 1 },
    { via: true },
    { edgeLine: -1 },
    { confidence: 'certain' },
    { next: [{ cursor: 'not-a-path-page' }] },
    { params: '(n: number)' },
    { unknownHopField: 'undeclared' },
  ])
    expect(schema.safeParse(path({ ...hop, ...invalid })).success).toBe(false);
});
