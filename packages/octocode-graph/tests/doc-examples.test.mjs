import assert from 'node:assert/strict';
import test from 'node:test';
import { createFixture, examplesIn, executeExample, readExamples, validateExamples } from '../scripts/check-doc-examples.mjs';

test('marked skill examples execute actual CLI commands and every continuation', t => {
  const report = validateExamples();
  assert.deepEqual(report.commands, ['check', 'diff', 'query', 'render']);
  assert.ok(report.pages > report.examples, 'small documented budgets exercise emitted continuations');
  t.diagnostic(`${report.examples} documentation examples; ${report.pages} CLI pages`);
});

test('documentation changes to an invalid query or incomplete command fail execution', t => {
  const fixture = createFixture();
  t.after(fixture.remove);
  for (const [kind, command, reason] of [
    ['query', 'metrics.packages', /not a query/],
    ['cli', 'octocode-graph render', /exit 2/],
    ['query', 'deps no-such-source.ts', /unknown|not found|no file/i],
  ]) {
    const [example] = examplesIn(`<!-- graph-example: ${kind} -->\`${command}\``, 'changed.md');
    assert.throws(() => executeExample(example, fixture), reason);
  }
});

test('malformed markers and unknown fixture placeholders cannot silently skip validation', t => {
  assert.throws(() => examplesIn('<!-- graph-example: shell -->`echo ignored`'), /must identify/);
  assert.throws(() => examplesIn('<!-- graph-example: query -->'), /must identify/);
  const fixture = createFixture();
  t.after(fixture.remove);
  const [example] = examplesIn('<!-- graph-example: query -->`deps <unknown>`');
  assert.throws(() => executeExample(example, fixture), /no fixture value/);
  const [external] = examplesIn('<!-- graph-example: query -->`search main --provider`');
  assert.throws(() => executeExample(external, fixture), /require integration fixtures/);
  assert.ok(readExamples().every(item => item.file.endsWith('.md') && item.line > 0));
});
