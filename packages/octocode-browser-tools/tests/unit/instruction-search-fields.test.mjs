import test from 'node:test';
import assert from 'node:assert/strict';
import { chromeInstructions } from '../../dist/engine/chrome-contract.mjs';

const SEARCH_FIELDS = ['includeHidden', 'includeIgnored', 'defaultExcludes'];

test('instructions keep structureSearch-only fields off localSearch', () => {
  const text = chromeInstructions;
  const local = text.match(/localSearch`([^`]*`[^`]*`)?/)?.[0] ?? '';
  assert.ok(local, 'localSearch is named');
  for (const field of SEARCH_FIELDS)
    assert.ok(!local.includes(field), `${field} attached to localSearch`);
  assert.match(text, /localSearch`[^`]*`rg -uu /);
  const structure = text.match(/structureSearch`[^`]*`[^`]*`/)?.[0] ?? '';
  for (const field of SEARCH_FIELDS)
    assert.ok(structure.includes(field), `structureSearch names ${field}`);
});
