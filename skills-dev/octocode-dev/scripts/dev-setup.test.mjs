import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CORE, withCore } from './dev-resolution-contract.mjs';

const platform = '@octocodeai/octocode-native-darwin-arm64';
const portal = 'portal:./packages/octocode-native/npm/darwin-arm64';
const sibling = 'file:../octocode-mcp-host/packages/octocode-core';

test('linking the sibling core keeps the link of a platform package that npm may not have yet', () => {
  assert.deepEqual(withCore({ [platform]: portal }, sibling), { [platform]: portal, [CORE]: sibling });
});

test('a reset drops the link to the core and nothing else', () => {
  assert.deepEqual(withCore({ [platform]: portal, [CORE]: sibling }, null), { [platform]: portal });
});

test('a published version pinned for the core survives a reset', () => {
  assert.deepEqual(withCore({ [CORE]: '21.8.0' }, null), { [CORE]: '21.8.0' });
});
