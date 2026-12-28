import assert from 'node:assert/strict';
import { test } from 'node:test';
import { npmView, publishedOwnVersion, unpublishedWorkspaceDependencies } from './prepublish.mjs';

const manifests = new Map([
  ['octocode-mcp', { name: 'octocode-mcp', version: '20.2.0' }],
  ['@octocodeai/config', { name: '@octocodeai/config', version: '1.0.0', private: true }],
]);
const extension = {
  dependencies: { 'octocode-mcp': '^20.2.0', '@octocodeai/config': '*', zod: '^4' },
};

test('a public workspace dependency missing from npm at its workspace version blocks the publish', () => {
  const asked = [];
  const view = spec => (asked.push(spec), spec === 'octocode-mcp@20.2.0' ? null : '9.9.9');
  assert.deepEqual(unpublishedWorkspaceDependencies(extension, manifests, view), ['octocode-mcp@20.2.0']);
  // Private workspace packages and registry-only dependencies are never asked about.
  assert.deepEqual(asked, ['octocode-mcp@20.2.0']);
});

test('the publish passes once npm serves the exact workspace version', () => {
  const view = spec => (spec === 'octocode-mcp@20.2.0' ? '20.2.0' : null);
  assert.deepEqual(unpublishedWorkspaceDependencies(extension, manifests, view), []);
});

test('a package whose own workspace version npm already serves is named, so its version gets bumped', () => {
  const browserTools = { name: '@octocodeai/octocode-browser-tools', version: '0.3.0' };
  const asked = [];
  const view = spec => (asked.push(spec), spec === `${browserTools.name}@${browserTools.version}` ? browserTools.version : null);
  assert.equal(publishedOwnVersion(browserTools, view), '@octocodeai/octocode-browser-tools@0.3.0');
  // Only the exact workspace version is asked about.
  assert.deepEqual(asked, ['@octocodeai/octocode-browser-tools@0.3.0']);
});

test('a version npm does not serve yet passes the own-version check', () => {
  const bumped = { name: '@octocodeai/octocode-browser-tools', version: '0.3.1' };
  // npm view answers nothing for an unpublished version of a published package.
  assert.equal(publishedOwnVersion(bumped, () => null), null);
  // An answer naming another version is not this one.
  assert.equal(publishedOwnVersion(bumped, () => '0.3.0'), null);
});

test('registry errors and malformed responses cannot clear the publish guard', () => {
  const spec = '@octocodeai/example@1.2.3';
  const failure = code => () => {
    throw Object.assign(new Error('registry unavailable'), {
      status: 1, stdout: JSON.stringify({ error: { code } }),
    });
  };
  for (const code of ['E401', 'E403', 'E429', 'E503', 'ETIMEDOUT']) {
    assert.throws(() => npmView(spec, failure(code)), /registry/);
  }
  for (const result of ['', '<html>', 'null', '"1.2.2"']) {
    assert.throws(() => npmView(spec, () => result));
  }
  assert.equal(npmView(spec, failure('E404')), null);
  assert.equal(npmView(spec, () => '"1.2.3"'), '1.2.3');
});
