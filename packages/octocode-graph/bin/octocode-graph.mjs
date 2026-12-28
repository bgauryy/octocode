#!/usr/bin/env node
import { runGraphCli } from '../dist/cli.js';

// A reader that closed the pipe (`| head`) ends the output; that is not an error.
process.stdout.on('error', error => {
  if (error.code === 'EPIPE') process.exit(0);
  throw error;
});

try {
  process.exitCode = await runGraphCli(process.argv.slice(2));
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 1;
}
