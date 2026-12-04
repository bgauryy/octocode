import { readFile, stat } from 'node:fs/promises';
import { runCampaign } from '../src/research.mjs';
try {
  const args = process.argv.slice(2);
  if (args.length > 1 || args[0]?.startsWith('-'))
    throw new Error('Usage: node tools/research.mjs [campaign.json]');
  if (args[0] && (await stat(args[0])).size > 1000000)
    throw new Error('Campaign specification exceeds 1 MB');
  const report = runCampaign(
    args[0] ? JSON.parse(await readFile(args[0], 'utf8')) : {}
  );
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  process.exitCode = report.summary.some(row => row.robust) ? 0 : 1;
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 2;
}
