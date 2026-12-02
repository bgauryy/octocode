#!/usr/bin/env node
import { fileURLToPath } from 'node:url';
const args = process.argv.slice(2);
try {
  if (args[0] === '/raw') {
    process.argv = [
      process.execPath,
      fileURLToPath(new URL('../dist/engine/cli.mjs', import.meta.url)),
      ...args.slice(1),
    ];
    await import('../dist/engine/cli.mjs');
  } else {
    // `mcp` / `--mcp` always starts the MCP server; bare invocation on an interactive TTY prints CLI help
    // instead of hanging silently on JSON-RPC stdin; piped bare invocation starts MCP as before.
    const isMcp = args[0] === '--mcp' || args[0] === 'mcp';
    const isBareTty = args.length === 0 && process.stdin.isTTY === true;
    const cli =
      isBareTty ||
      args[0] === '/cli' ||
      ['--help', '-h', '--version'].includes(args[0]) ||
      (!isMcp && args[0] !== undefined && !args[0].startsWith('-'));
    const entry = await import(cli ? '../dist/cli.js' : '../dist/mcp.js');
    process.exitCode = await (cli
      ? entry.runChromeCli(args[0] === '/cli' ? args.slice(1) : args)
      : entry.runChromeMcp(isMcp ? args.slice(1) : args));
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = error.exitCode ?? 1;
}
