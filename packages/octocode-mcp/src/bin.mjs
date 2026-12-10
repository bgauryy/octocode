#!/usr/bin/env node
// The `octocode-mcp` bin as published: start the Node launcher. The build copies
// this file to out/octocode-mcp. A dynamic import loads the launcher whether
// Node reads this extensionless file as an ES module or as CommonJS.
import('../dist/index.js').catch(err => {
  process.stderr.write(`${err instanceof Error ? err.message : String(err)}\n`);
  process.exitCode = 5;
});
