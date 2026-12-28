import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { repeat, active, modes } from './live.mjs';
import { benchmark } from './agent.mjs';
import { controls } from './boxes.mjs';

const scratch = process.argv[3];
const root = resolve(import.meta.dirname, '../../../..');
assert.equal(process.cwd(), root, 'Run from the repository root');
assert(
  modes.includes(active) && scratch,
  `Usage: node run.mjs ${modes.join('|')} <scratch directory>`
);
const dir = mkdtempSync(join(resolve(scratch), 'run-'));
process.stdout.write(`${relative(root, dir)}\n`);
if (active === '--live-pools') repeat(dir);
else {
  const fixtures = mkdtempSync(join(dir, 'fixtures-'));
  try {
    const folder = relative(root, fixtures);
    if (active === '--live-boxes') controls(dir, folder);
    else await benchmark(dir, folder, active === '--live-followup');
  } finally {
    rmSync(fixtures, { recursive: true, force: true });
  }
}
