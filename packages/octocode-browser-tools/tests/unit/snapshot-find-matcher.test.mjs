import test from 'node:test';
import assert from 'node:assert/strict';
import {
  parseFind,
  findRows,
} from '../../dist/engine/cdp-checks/snapshot-find.mjs';

test('plain text is a case-insensitive substring; /re/flags is a regex', () => {
  assert.equal(parseFind('buy').test('Add BUY now'), true);
  assert.equal(parseFind('/^Buy \\d$/').test('Buy 7'), true);
  assert.equal(parseFind('/^buy/').test('Buy 7'), false);
  assert.equal(parseFind('/^buy/i').test('Buy 7'), true);
});

test('an invalid regular expression is refused', () => {
  assert.throws(() => parseFind('/(x/'), /not a valid regular expression/);
  assert.throws(() => parseFind('/x/zz'), /not a valid regular expression/);
});

test('matches carry their region path and a bounded context', () => {
  const ref = (name, role = 'button') => ({
    role,
    name,
    fullName: name,
    backendDOMNodeId: 1,
    interactive: true,
  });
  const useful = [ref('a'), ref('b'), ref('c'), ref('d')];
  const regions = [
    { role: 'main', name: '', backendDOMNodeId: 9, start: 1, end: 3 },
  ];
  const rows = findRows(parseFind('c'), useful, [], regions);
  assert.equal(rows.length, 1);
  assert.equal(rows[0].ref, 'e3');
  assert.match(rows[0].lines[0], /main/);
  assert.equal(rows[0].lines.length, 1 + 3, 'path plus one item either side');
});
