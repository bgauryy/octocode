import test from 'node:test';
import assert from 'node:assert/strict';
import { checkLogic, checkGame } from '../scripts/check-model.mjs';

const rule = ['implies', 'retry', 'success'];
const disabled = ['not', 'retry'];

test('entailment includes a witness for failed inference and flags unreachable antecedents', () => {
  const result = checkLogic({ premises: [rule, 'success'], claim: 'retry' });
  assert.equal(result.entailed, false);
  assert.deepEqual(result.counterexample, { retry: false, success: true });
  const vacuous = checkLogic({ premises: [disabled], claim: rule });
  assert.equal(vacuous.entailed, true);
  assert.equal(vacuous.tautology, false);
  assert.equal(vacuous.antecedentReachable, false);
  assert.equal(checkLogic({ premises: ['retry', rule], claim: 'success' }).entailed, true);
});

test('separate tautology, contradiction and inconsistent premises', () => {
  assert.equal(checkLogic({ premises: [], claim: ['or', 'retry', disabled] }).tautology, true);
  assert.equal(checkLogic({ premises: [], claim: ['and', 'retry', disabled] }).contradiction, true);
  const bad = checkLogic({ premises: ['retry', disabled], claim: 'anything' });
  assert.equal(bad.premiseModels, 0);
  assert.equal(bad.entailed, null);
});

test('reject invalid operators, arity and excessive work before enumeration', () => {
  for (const claim of [['eval', 'x'], ['and', 'x'], ['not', 'x', 'y'], 0, '__proto__', [], {}]) {
    assert.throws(() => checkLogic({ premises: [], claim }));
  }
  assert.throws(() => checkLogic({ premises: Array.from({ length: 13 }, (_, i) => `p${i}`), claim: 'p1' }));
  assert.throws(() => checkLogic({ premises: Array(130).fill('x'), claim: 'x' }));
});

test('find all mutual best responses including ties, rectangular games and negative payoffs', () => {
  const game = payoffs => checkGame({ rows: ['A','B'], columns: ['L','R'], payoffs }).pureNash;
  assert.deepEqual(game([[[3,3],[0,4]],[[4,0],[1,1]]]), [['B','R']]);
  assert.deepEqual(game([[[1,-1],[-1,1]],[[-1,1],[1,-1]]]), []);
  assert.deepEqual(game([[[2,1],[0,0]],[[0,0],[1,2]]]), [['A','L'],['B','R']]);
  const tied = checkGame({ rows: ['A','B'], columns: ['L'], payoffs: [[[-2,0]],[[-2,1]]] });
  assert.deepEqual(tied.pureNash, [['A','L'],['B','L']]);
});

test('payoffs require unique labels and one finite pair per cell', () => {
  for (const payoffs of [[], [[]], [[[1]]], [[[1, Infinity]]], [[[1,'2']]], [[[0,0],[0,0]]]]) {
    assert.throws(() => checkGame({ rows: ['A'], columns: ['L'], payoffs }));
  }
  assert.throws(() => checkGame({ rows: ['A','A'], columns: ['L'], payoffs: [[[0,0]],[[1,2]]] }));
});
