/**
 * Whether these arguments start the MCP server under the native binary's
 * entry rule: bare `mcp`, or no arguments with stdin not a terminal (an MCP
 * client spawned it). Only a failed start asks: the binary decides every other time.
 */
export function servesMcp(
  argv: readonly string[],
  stdinIsTerminal: boolean | undefined
): boolean {
  return argv.length === 0
    ? !stdinIsTerminal
    : argv.length === 1 && argv[0] === 'mcp';
}
