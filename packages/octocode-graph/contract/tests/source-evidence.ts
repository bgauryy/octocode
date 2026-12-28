export const sourceDigest = 'a'.repeat(64);

export function sourceOrigin(
  startByte: number,
  endByte: number,
  unit = 'unit:decoded'
) {
  return {
    analysisUnitId: unit,
    segments: [
      {
        sourceRange: { startByte, endByte },
        analysis: 'included',
        branches: [{ kind: 'unmapped', reason: 'rawSourceUnavailable' }],
      },
    ],
  };
}

export const sourceEvidence = {
  snapshots: [],
  representations: [
    {
      id: 'representation:decoded',
      sourceDigest,
      byteLength: 100,
      producer: { id: 'direct-string', version: '1' },
      sourceIds: [],
    },
  ],
  units: [
    {
      id: 'unit:decoded',
      adapter: { id: 'test-provider', version: '1' },
      operation: 'declarations',
      representationId: 'representation:decoded',
      regions: [{ startByte: 0, endByte: 100 }],
    },
  ],
};
