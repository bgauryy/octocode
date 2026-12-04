import { readFileSync } from 'node:fs';
import { replayRuntime } from '../src/runtime-replay.mjs';

try {
  const [flow, capture, ...rest] = process.argv.slice(2);
  if (!flow || !capture || rest.length)
    throw new Error('Usage: node tools/replay.mjs FLOW.json CAPTURE.json');
  const report = replayRuntime(
    JSON.parse(readFileSync(flow, 'utf8')),
    JSON.parse(readFileSync(capture, 'utf8'))
  );
  console.log(JSON.stringify(report, null, 2));
  process.exitCode = report.match ? 0 : 1;
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 2;
}
