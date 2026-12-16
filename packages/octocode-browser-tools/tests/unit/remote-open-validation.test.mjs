// `open {remote}` input rules that need no browser.
import test from 'node:test';
import assert from 'node:assert/strict';

import { chromeSchemaFor } from '../../src/contract/chrome.ts';
const open = input => chromeSchemaFor('open').safeParse(input);
const paths = result => result.error.issues.map(i => i.path.join('.'));
const remote = 'wss://connect.example.test/session?apiKey=abc';

test('remote with consent and a ws/wss/http/https URL is accepted', () => {
  for (const url of [
    remote,
    'ws://127.0.0.1:9222/devtools/browser/x',
    'http://host:9222',
    'https://host/path?k=v',
  ])
    assert.equal(open({ remote: url, acknowledge: true }).success, true, url);
});

test('remote is refused without consent and for other schemes', () => {
  assert.ok(paths(open({ remote })).includes('acknowledge'));
  for (const bad of ['ftp://host/x', 'host:9222', 'not a url'])
    assert.ok(
      paths(open({ remote: bad, acknowledge: true })).includes('remote')
    );
});

test('remote refuses to combine with options that launch or attach elsewhere', () => {
  const combos = {
    headless: true,
    attach: true,
    defaultBrowser: true,
    noSandbox: true,
    cookies: { domains: ['example.com'] },
    launch: { windowSize: '800x600' },
  };
  for (const [key, value] of Object.entries(combos)) {
    const result = open({
      remote,
      acknowledge: true,
      port: 9460,
      [key]: value,
    });
    assert.equal(result.success, false, key);
    assert.ok(paths(result).includes(key), `${key}: ${paths(result)}`);
  }
});

test('a refusal never echoes the remote URL', () => {
  const result = open({
    remote: 'ftp://u:topsecret@host/x?k=topsecret',
    acknowledge: true,
  });
  assert.ok(!JSON.stringify(result.error.issues).includes('topsecret'));
});
