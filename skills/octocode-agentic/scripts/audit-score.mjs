#!/usr/bin/env node
import { readFileSync } from 'node:fs';
import { isMainModule } from './lib/entrypoint.mjs';
import { fail } from './lib/fail.mjs';

const help = `Score a full 13-layer harness audit. Usage: node scripts/audit-score.mjs layers.json
Supply an array of 13 objects. Each has a unique integer layer (1..13) and a verdict.
pass and fail require nonblank evidence. unknown and na require a nonblank reason.
Returns counts, coverage (assessed/applicable) and passRate (passed/assessed) as
fractions, or null for an empty denominator. Does not verify evidence or print it.
Exit 0 all applicable layers passed, 1 failed or incomplete, 2 invalid input.`;

export function scoreAudit(rows) {
  if (!Array.isArray(rows) || rows.length !== 13) throw new Error('Give exactly 13 layer rows.');
  const layers = { pass: [], fail: [], unknown: [], na: [] };
  const seen = new Set();
  for (const row of rows) {
    const { layer, verdict } = row ?? {};
    if (!Number.isInteger(layer) || layer < 1 || layer > 13 || seen.has(layer)) {
      throw new Error('Each layer number from 1 through 13 must occur once.');
    }
    seen.add(layer);
    if (typeof verdict !== 'string' || !Object.hasOwn(layers, verdict)) {
      throw new Error(`Layer ${layer} requires pass, fail, unknown or na.`);
    }
    const field = verdict === 'pass' || verdict === 'fail' ? 'evidence' : 'reason';
    if (typeof row[field] !== 'string' || !row[field].trim()) {
      throw new Error(`Layer ${layer} requires ${field}.`);
    }
    layers[verdict].push(layer);
  }
  const passed = layers.pass.length;
  const assessed = passed + layers.fail.length;
  const applicable = assessed + layers.unknown.length;
  return {
    ok: applicable > 0 && passed === applicable,
    layers, passed, assessed, applicable,
    coverage: applicable ? assessed / applicable : null,
    passRate: assessed ? passed / assessed : null,
  };
}

function main(args) {
  if (args.includes('--help') || args.includes('-h')) return console.log(help);
  if (args.length !== 1 || args[0].startsWith('-')) fail('invalidArguments', 'Expected layers.json. See --help.', 2);
  let input;
  try { input = JSON.parse(readFileSync(args[0], 'utf8')); }
  catch { fail('invalidInput', 'Cannot read the audit file or parse its JSON.', 2); }
  try {
    const score = scoreAudit(input);
    console.log(JSON.stringify(score));
    if (!score.ok) process.exitCode = 1;
  } catch (error) {
    fail('invalidInput', error.message, 2);
  }
}

if (isMainModule(import.meta.url)) main(process.argv.slice(2));
