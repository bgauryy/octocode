import { expect, it } from 'vitest';
import { directToolOutputSchema } from '@octocodeai/octocode-core/schema';
import { envelope } from './support.ts';

const graph = { id: 'snapshot', root: '/workspace', createdAt: '2026-10-26' };
it('keeps extraction checkpoint work distinct from complete-snapshot reuse', () => {
  const extraction = {
    parsedFiles: 2,
    reusedFiles: 4,
    resumedFiles: 3,
    checkpointedFiles: 5,
    spilledBytes: 4096,
    memoryOnlyFiles: 1,
    maxSpillBytes: 1048576,
    maxMemoryOnlyBytes: 65536,
  };
  for (const tool of ['graphBuild', 'graphQuery'] as const) {
    const data = envelope(
      tool === 'graphBuild'
        ? { graph: graph.id, extraction }
        : { graph, operation: 'stats', extraction }
    );
    expect(directToolOutputSchema(tool).parse(data)).toEqual(data);
  }
});
