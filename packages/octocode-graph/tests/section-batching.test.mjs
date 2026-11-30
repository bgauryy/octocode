import assert from 'node:assert/strict';
import test from 'node:test';
import { readSectionRows } from '../src/runtime/section.ts';

test('export partitions cover the native inventory exactly once, including unlisted files', async () => {
  const files = ['a.ts', 'b.ts', 'c.ts', 'native-only.ts'];
  const seen = new Map();
  const walk = async fields =>
    fields.map(field => {
      if (field.operation === 'find')
        return { rows: files.map(id => ({ id })) };
      const targets = field.target ?? [];
      const own = seen.get(field.operation) ?? [];
      own.push(...targets);
      seen.set(field.operation, own);
      return { rows: targets.map(file => ({ file })) };
    });
  const { pages } = await readSectionRows({
    counts: {
      nodes: files.length,
      edges: files.length,
      nodesByKind: { file: files.length },
    },
    jobs: 2,
    graphBatch: 2,
    fileGroup: 2,
    partitions: [
      ['a.ts', 'b.ts'],
      ['b.ts', 'c.ts', 'absent.ts'],
    ],
    walk,
  });
  for (const operation of ['witnesses', 'symbols'])
    assert.deepEqual(seen.get(operation).toSorted(), files.toSorted());
  assert.deepEqual(
    pages[4].rows.map(row => row.file).toSorted(),
    files.toSorted()
  );
});

test('queued section batches preserve evidence order when requests finish out of order', async () => {
  const jobs = 2,
    graphBatch = 2,
    fileGroup = 2;
  const files = Array.from({ length: fileGroup * 4 }, (_, i) => `f${i}.ts`);
  const completions = [];
  let started = 0,
    active = 0,
    peak = 0,
    release;
  const walk = async fields => {
    const index = started++;
    peak = Math.max(peak, ++active);
    if (index % 2 === 0)
      await new Promise(resolve => {
        release = resolve;
      });
    completions.push(index);
    active--;
    if (index % 2) release();
    return fields.map(field => ({
      rows:
        field.operation === 'find'
          ? files.map(id => ({ id }))
          : (field.target ?? []).map(file => ({
              file,
              operation: field.operation,
            })),
    }));
  };
  const { pages } = await readSectionRows({
    counts: {
      nodes: files.length,
      edges: files.length,
      nodesByKind: { file: files.length },
    },
    jobs,
    graphBatch,
    fileGroup,
    walk,
  });
  assert.equal(peak, jobs);
  assert.ok(started > jobs);
  assert.deepEqual(
    completions,
    Array.from({ length: started }, (_, i) => (i % 2 ? i - 1 : i + 1))
  );
  for (const [index, operation] of ['witnesses', 'symbols'].entries())
    assert.deepEqual(
      pages[4 + index].rows,
      files.map(file => ({ file, operation }))
    );
});
