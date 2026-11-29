#!/usr/bin/env node
// Prints the served MCP tool cost per preset, including annotations and instructions. Tokens are an
// ESTIMATE (characters / 4), not a tokenizer count.
// Usage: node tools/measure-surface.mjs [--json] [--tools=<group|tool>[,..]]   (needs `yarn build`)
import { resolve } from 'node:path';
import { connectStdio } from '../dist/runtime.js';
import { presets, toolGroups } from '../dist/runtime.js';

const bin = resolve(import.meta.dirname, '../bin/octocode-chrome-devtools.mjs');
const tokens = chars => Math.ceil(chars / 4);

/** Keep all tool pages. Retain the normalized schema projection for existing budget checks. */
export async function measureClient(client, preset) {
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
    preset,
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

export async function measure(preset, { tools: extra } = {}) {
  const client = await connectStdio({
    command: process.execPath,
    args: [
      bin,
      '--mcp',
      '--preset',
      preset,
      ...(extra ? ['--tools', extra] : []),
    ],
  });
  try {
    return await measureClient(client, extra ? `${preset}+${extra}` : preset);
  } finally {
    await client.close();
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const results = [];
  for (const preset of Object.keys(presets))
    results.push(await measure(preset));
  if (process.argv.includes('--json')) console.log(JSON.stringify(results));
  else {
    console.log(
      'Characters/4 estimates, not tokenizer counts. Includes all served tool fields and server instructions; excludes protocol framing and later guide/result loads.'
    );
    console.log(
      'preset   tools  tools(est)  instructions(est)  total(est)  total(bytes)'
    );
    for (const r of results)
      console.log(
        `${r.preset.padEnd(8)} ${String(r.rows.length).padStart(5)}  ${String(tokens(r.servedToolChars)).padStart(10)}  ${String(tokens(r.instructionChars)).padStart(17)}  ${String(tokens(r.surfaceChars)).padStart(10)}  ${String(r.surfaceBytes).padStart(12)}`
      );
    const research = results.find(r => r.preset === 'research');
    console.log('\nadded to research  +tools  +tokens(est)');
    for (const group of [
      ...Object.keys(toolGroups),
      ...process.argv
        .filter(a => a.startsWith('--tools='))
        .map(a => a.slice(8)),
    ]) {
      const withGroup = await measure('research', { tools: group });
      console.log(
        `${group.padEnd(18)} ${String(withGroup.rows.length - research.rows.length).padStart(6)}  ${String(tokens(withGroup.surfaceChars - research.surfaceChars)).padStart(11)}`
      );
    }
    const full = results.find(r => r.preset === 'full');
    console.log('\ntool         tokens(est)  schema chars');
    for (const row of [...full.rows].sort(
      (a, b) => b.servedChars - a.servedChars
    ))
      console.log(
        `${row.name.padEnd(12)} ${String(tokens(row.servedChars)).padStart(11)}  ${String(row.schemaChars).padStart(12)}`
      );
  }
}
