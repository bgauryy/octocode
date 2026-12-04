import { readFileSync } from 'node:fs';
import { compileArrivals } from '../src/arrivals.mjs';
import { Simulator } from '../src/engine.mjs';

try {
  const [path, ...rest] = process.argv.slice(2);
  if (!path || rest.length)
    throw new Error('Usage: node tools/arrivals.mjs WORKLOAD.json');
  const { flow, arrivals } = compileArrivals(
    JSON.parse(readFileSync(path, 'utf8'))
  );
  const sim = new Simulator(flow).run();
  const times = new Map();
  for (const event of sim.events) {
    if (event.type !== 'start') continue;
    if (!times.has(event.task)) times.set(event.task, event.time);
  }
  const occurrences = arrivals.map(job => {
    const started = job.tasks
      .map(id => times.get(id))
      .filter(time => time !== undefined);
    return {
      ...job,
      firstStart: started.length ? Math.min(...started) : null,
      complete: job.tasks.every(id => sim.tasks.get(id).status === 'done'),
    };
  });
  console.log(
    JSON.stringify(
      {
        status: sim.status,
        time: sim.time,
        metrics: sim.metrics,
        arrivals: occurrences,
        findings: sim.findings,
      },
      null,
      2
    )
  );
  process.exitCode = sim.status === 'complete' ? 0 : 1;
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 2;
}
