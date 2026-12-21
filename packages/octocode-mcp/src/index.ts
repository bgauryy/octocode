// `octocode-mcp`, the MCP server and the CLI: starts the native binary with its
// arguments unchanged. The binary applies the entry rule (bare on a pipe: the
// MCP server; bare in a terminal: help; `mcp`: the server; anything else: a
// CLI command) and owns the protocol, the tools and the configuration. When
// the binary cannot start, an MCP client gets the reason as the answer to its
// first request; a person or a script gets it on stderr, exit 5.
import { runCLI } from './cli/index.js';
import { errorMessage } from './cli/native-delegate.js';
import { servesMcp } from './serves-mcp.js';

const argv = process.argv.slice(2);
runCLI(argv).catch((error: unknown) => {
  if (servesMcp(argv, process.stdin.isTTY)) {
    void import('./startup-failure.js').then(({ failStartup }) => {
      failStartup(`Server initialization failed: ${errorMessage(error)}`);
    });
  } else {
    console.error(errorMessage(error));
    process.exitCode = 5;
  }
});
