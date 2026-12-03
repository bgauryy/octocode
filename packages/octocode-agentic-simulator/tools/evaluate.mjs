import { readFile, stat } from 'node:fs/promises';
import { Simulator } from '../src/engine.mjs';
import { composeFlow } from '../src/flows.mjs';
import { assess, sweep, runChecks } from '../src/workbench.mjs';

const [file, ...flags] = process.argv.slice(2);
if (!file || flags.some(flag => !['--suite', '--sweep'].includes(flag))) {
  process.stderr.write(
    'Usage: node tools/evaluate.mjs <flow.json> [--suite] [--sweep]\n'
  );
  process.exitCode = 2;
} else {
  try {
    if ((await stat(file)).size > 1000000) throw new Error('Flow exceeds 1 MB');
    const input = JSON.parse(await readFile(file, 'utf8'));
    const sim = new Simulator(input.modules ? composeFlow(input) : input).run();
    const report = {
      status: sim.status,
      metrics: sim.metrics,
      assessment: assess(sim),
      findings: sim.findings,
      checks: flags.includes('--suite') ? runChecks(sim.flow) : undefined,
      candidates: flags.includes('--sweep') ? sweep(sim.flow) : undefined,
    };
    process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    process.exitCode =
      sim.status !== 'complete'
        ? 1
        : report.checks?.some(c => c.status === 'review')
          ? 1
          : 0;
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 2;
  }
}
