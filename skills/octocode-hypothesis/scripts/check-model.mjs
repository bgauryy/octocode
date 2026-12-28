#!/usr/bin/env node
// Source in skills/common. Regenerate standalone copies with skills/common/build.mjs.
import { readFileSync } from 'node:fs';
import { isMainModule } from './lib/entrypoint.mjs';
import { fail, errorMessage } from './lib/fail.mjs';

function requireShape(condition, message) {
  if (!condition) throw new Error(message);
}

const operators = new Map([
  ['not', a => !a],
  ['and', (a, b) => a && b],
  ['or', (a, b) => a || b],
  ['implies', (a, b) => !a || b],
  ['iff', (a, b) => a === b],
]);

export function checkLogic({ premises, claim }) {
  const atoms = new Set();
  let nodes = 0;
  function validate(term) {
    requireShape(++nodes <= 128, 'Use at most 128 formula nodes in total.');
    if (typeof term === 'string') {
      requireShape(/^[a-zA-Z][a-zA-Z0-9_]*$/.test(term), 'Use identifier strings for atoms.');
      atoms.add(term);
      requireShape(atoms.size <= 12, 'Use at most 12 distinct atoms.');
      return;
    }
    requireShape(Array.isArray(term) && operators.has(term[0]), 'Expected an atom or an operator array.');
    requireShape(term.length === operators.get(term[0]).length + 1, 'Incorrect operator arity.');
    term.slice(1).forEach(validate);
  }
  requireShape(Array.isArray(premises), 'Provide a premises array.');
  premises.forEach(validate);
  validate(claim);
  const names = [...atoms];
  const valuations = 2 ** names.length;
  let premiseModels = 0;
  let claimModels = 0;
  let counterexample = null;
  let antecedentReachable = Array.isArray(claim) && claim[0] === 'implies' ? false : null;
  for (let mask = 0; mask < valuations; mask++) {
    const values = Object.fromEntries(names.map((name, i) => [name, Boolean(mask & (1 << i))]));
    function holds(term) {
      return typeof term === 'string' ? values[term] : operators.get(term[0])(...term.slice(1).map(holds));
    }
    const conclusion = holds(claim);
    if (conclusion) claimModels++;
    if (!premises.every(holds)) continue;
    premiseModels++;
    if (!conclusion) counterexample ??= values;
    if (antecedentReachable === false && holds(claim[1])) antecedentReachable = true;
  }
  return {
    valuations, premiseModels, tautology: claimModels === valuations, contradiction: claimModels === 0,
    entailed: premiseModels ? counterexample === null : null, counterexample, antecedentReachable,
    limit: 'Classical propositional model only. Zero premise models blocks a substantive verdict.',
  };
}

export function checkGame({ rows, columns, payoffs }) {
  for (const labels of [rows, columns]) {
    requireShape(Array.isArray(labels) && labels.length > 0 && labels.length <= 64 &&
      labels.every(s => typeof s === 'string' && s.trim() && s === s.trim()) &&
      new Set(labels).size === labels.length, 'Use 1 to 64 unique, trimmed action names per player.');
  }
  requireShape(Array.isArray(payoffs) && payoffs.length === rows.length &&
    payoffs.every(row => Array.isArray(row) && row.length === columns.length &&
      row.every(pair => Array.isArray(pair) && pair.length === 2 && pair.every(Number.isFinite))),
  'Supply one finite [row utility, column utility] pair per cell.');
  const rowBest = columns.map((_, j) => Math.max(...payoffs.map(row => row[j][0])));
  const columnBest = payoffs.map(row => Math.max(...row.map(pair => pair[1])));
  const pureNash = [];
  payoffs.forEach((row, i) => row.forEach(([a, b], j) => {
    if (a === rowBest[j] && b === columnBest[i]) pureNash.push([rows[i], columns[j]]);
  }));
  return { pureNash, limit: 'Pure strategies only, exact numeric ties. No behavioral or welfare prediction.' };
}

if (isMainModule(import.meta.url)) {
  const [mode, path, ...rest] = process.argv.slice(2);
  const usage = 'Usage: node check-model.mjs --logic|--game <file.json>';
  if (mode === '--help') console.log(usage);
  else {
    if (!path || rest.length || !['--logic', '--game'].includes(mode)) fail('USAGE', usage, 2);
    try {
      const data = JSON.parse(readFileSync(path, 'utf8'));
      console.log(JSON.stringify(mode === '--logic' ? checkLogic(data) : checkGame(data)));
    } catch (error) {
      fail('INVALID_MODEL', errorMessage(error), 2);
    }
  }
}
