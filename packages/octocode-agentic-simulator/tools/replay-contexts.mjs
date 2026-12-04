import { readFileSync } from 'node:fs';
import { replayRequestContexts } from '../src/request-replay.mjs';

try {
  const [capture, ...rest] = process.argv.slice(2);
  if (!capture || rest.length)
    throw new Error('Usage: node tools/replay-contexts.mjs CAPTURE.json');
  const frames = Array.from(
    replayRequestContexts(JSON.parse(readFileSync(capture, 'utf8'))),
    ({ messages, tools, ...frame }) => ({
      ...frame,
      messageCount: messages.length,
      toolCount: tools.length,
    })
  );
  console.log(JSON.stringify(frames, null, 2));
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 2;
}
