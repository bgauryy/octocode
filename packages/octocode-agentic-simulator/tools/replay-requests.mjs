import { readFileSync } from 'node:fs';
import { compareRequestReplay } from '../src/request-replay.mjs';

try {
  const [capture, rerun, ...rest] = process.argv.slice(2);
  if (!capture || !rerun || rest.length)
    throw new Error(
      'Usage: node tools/replay-requests.mjs CAPTURE.json RERUN.json'
    );
  const report = compareRequestReplay(
    JSON.parse(readFileSync(capture, 'utf8')),
    JSON.parse(readFileSync(rerun, 'utf8'))
  );
  console.log(JSON.stringify(report, null, 2));
  process.exitCode = report.match ? 0 : 1;
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 2;
}
