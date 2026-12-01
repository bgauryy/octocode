#!/usr/bin/env node
// Prints the served MCP tool cost (all tools enabled, no presets), including annotations and instructions.
// Tokens are an ESTIMATE (characters / 4), not a tokenizer count.
// Usage: node tools/measure-surface.mjs [--json]   (needs `yarn build`)
import { resolve } from 'node:path';
const { connectStdio } = await import('@octocodeai/mcp-to-cli').catch(
  () => import('../../mcp-to-cli/dist/index.js')
);

const bin = resolve(import.meta.dirname, '../bin/octocode-browser-tools.mjs');
const tokens = chars => Math.ceil(chars / 4);

export async function measureClient(client) {
  const tools = [];
  const cursors = new Set();
  let cursor;
  do {
    const page = await client.listTools(cursor ? { cursor } : undefined);
    tools.push(...page.tools);
    cursor = page.nextCursor;
    if (cursor && cursors.has(cursor))
      throw Error(`Repeated tools/list cursor: ${cursor}`);
    if (cursor) cursors.add(cursor);
  } while (cursor);
  const rows = tools.map(tool => {
    const served = JSON.stringify(tool);
    return {
      name: tool.name,
      chars: JSON.stringify({
        name: tool.name,
        description: tool.description ?? '',
        inputSchema: tool.inputSchema,
      }).length,
      schemaChars: JSON.stringify(tool.inputSchema).length,
      connectionChars: JSON.stringify(tool.inputSchema.properties?.connection)
        ?.length,
      servedChars: served.length,
      servedBytes: Buffer.byteLength(served),
    };
  });
  const instructions = client.getInstructions() ?? '';
  const servedToolChars = rows.reduce((sum, row) => sum + row.servedChars, 0);
  const servedToolBytes = rows.reduce((sum, row) => sum + row.servedBytes, 0);
  return {
    rows,
    chars: rows.reduce((sum, row) => sum + row.chars, 0),
    instructionChars: instructions.length,
    instructionBytes: Buffer.byteLength(instructions),
    servedToolChars,
    servedToolBytes,
    surfaceChars: servedToolChars + instructions.length,
    surfaceBytes: servedToolBytes + Buffer.byteLength(instructions),
  };
}

export async function measure() {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    return await measureClient(client);
  } finally {
    await client.close();
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const r = await measure();
  if (process.argv.includes('--json')) console.log(JSON.stringify(r));
  else {
    console.log(
      'Characters/4 estimates, not tokenizer counts. Includes all served tool fields and server instructions; excludes protocol framing and later guide/result loads.'
    );
    console.log(
      'surface  tools  tools(est)  instructions(est)  total(est)  total(bytes)'
    );
    console.log(
      `unified  ${String(r.rows.length).padStart(5)}  ${String(tokens(r.servedToolChars)).padStart(10)}  ${String(tokens(r.instructionChars)).padStart(17)}  ${String(tokens(r.surfaceChars)).padStart(10)}  ${String(r.surfaceBytes).padStart(12)}`
    );
    console.log('\ntool         tokens(est)  schema chars');
    for (const row of [...r.rows].sort((a, b) => b.servedChars - a.servedChars))
      console.log(
        `${row.name.padEnd(12)} ${String(tokens(row.servedChars)).padStart(11)}  ${String(row.schemaChars).padStart(12)}`
      );
  }
}
