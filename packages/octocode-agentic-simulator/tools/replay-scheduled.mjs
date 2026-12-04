import { readFileSync } from 'node:fs';
import { replayScheduledRequests } from '../src/scheduled-replay.mjs';

try {
  const [flowPath, capturePath, bindingsPath, flag, ...rest] =
    process.argv.slice(2);
  if (
    !flowPath ||
    !capturePath ||
    !bindingsPath ||
    rest.length ||
    (flag && flag !== '--allow-estimated')
  )
    throw new Error(
      'Usage: node tools/replay-scheduled.mjs FLOW.json CAPTURE.json BINDINGS.json [--allow-estimated]'
    );
  const read = path => JSON.parse(readFileSync(path, 'utf8'));
  const report = replayScheduledRequests(
    read(flowPath),
    read(capturePath),
    read(bindingsPath),
    {
      allowEstimated: flag === '--allow-estimated',
    }
  );
  console.log(JSON.stringify(report, null, 2));
  process.exitCode =
    report.status === 'complete' &&
    report.scheduled.every(frame => frame.attempts.length)
      ? 0
      : 1;
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 2;
}
