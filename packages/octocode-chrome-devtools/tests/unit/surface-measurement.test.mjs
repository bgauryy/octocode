import test from 'node:test';
import assert from 'node:assert/strict';
import { measureClient } from '../../tools/measure-surface.mjs';

test('surface measurement counts every tool page, annotations and instructions in their stated units', async () => {
  const tools = [
    {
      name: 'first',
      description: 'Read café',
      inputSchema: { type: 'object' },
      annotations: { readOnlyHint: true },
    },
    { name: 'second', inputSchema: { type: 'object' } },
  ];
  const instructions = 'Read the saved evidence. שלום';
  const calls = [];
  const result = await measureClient(
    {
      listTools: async input => {
        calls.push(input);
        return input?.cursor === 'next'
          ? { tools: [tools[1]] }
          : { tools: [tools[0]], nextCursor: 'next' };
      },
      getInstructions: () => instructions,
    },
    'fixture'
  );
  assert.deepEqual(calls, [undefined, { cursor: 'next' }]);
  assert.deepEqual(
    result.rows.map(row => row.name),
    tools.map(tool => tool.name)
  );
  const served = tools.map(tool => JSON.stringify(tool)).join('');
  assert.equal(result.surfaceChars, served.length + instructions.length);
  assert.equal(result.surfaceBytes, Buffer.byteLength(served + instructions));
  assert.ok(result.surfaceBytes > result.surfaceChars);
  assert.ok(result.servedToolChars > result.chars);
  assert.equal(result.instructionBytes, Buffer.byteLength(instructions));
});

test('a repeated tool cursor fails instead of reporting an incomplete surface', async () => {
  await assert.rejects(
    measureClient(
      { listTools: async () => ({ tools: [], nextCursor: 'same' }) },
      'fixture'
    ),
    /Repeated tools\/list cursor/
  );
});
