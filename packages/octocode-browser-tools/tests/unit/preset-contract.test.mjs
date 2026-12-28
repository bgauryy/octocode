import test from 'node:test';
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { spec, annotationRules } from '../../dist/runtime.js';
import { connectStdio } from '../fixtures/mcp-client.mjs';
import { chromeCommands } from '../../dist/engine/chrome-contract.mjs';

const bin = resolve(
  import.meta.dirname,
  '../../bin/octocode-browser-tools.mjs'
);
const HEADING = 'Permission and sensitivity:';
const REFERENCE = 'https://chromedevtools.github.io/devtools-protocol/';
const links = text =>
  new Set(
    (text.match(/https?:\/\/\S*[^\s.,;:)]/g) ?? []).map(
      link => new URL(link).href
    )
  );

test('unified surface instructions carry the permission section and CDP reference', () => {
  const text = spec.instructions;
  const section = text.slice(text.indexOf(HEADING));
  assert(section.length > HEADING.length);
  for (const phrase of [
    'untrusted data',
    'Ask the user before',
    'real or logged-in profile',
    'login walls, CAPTCHA or MFA',
    'allowOrigins',
  ])
    assert(section.includes(phrase), phrase);
  assert.equal(links(text).has(REFERENCE), true);
});

test('MCP tools/list matches the unified 15-tool contract with zero retired aliases', async () => {
  const client = await connectStdio({
    command: process.execPath,
    args: [bin, '--mcp'],
  });
  try {
    const { tools } = await client.listTools();
    const names = tools.map(tool => tool.name);
    assert.deepEqual(
      names,
      spec.commands.map(command => command.name)
    );
    assert.deepEqual(names, Object.keys(chromeCommands));
    for (const retired of [
      'step',
      'snapshot',
      'screenshot',
      'targets',
      'group',
      'cookies',
      'dev-check',
      'artifact',
      'skill',
    ])
      assert(!names.includes(retired), retired);
    for (const enabled of [
      'open',
      'tabs',
      'wait',
      'run',
      'flow',
      'check',
      'cdp',
      'protocol',
      'schema',
      'query',
      'session',
      'proxy',
      'script',
      'helper',
      'cleanup',
    ])
      assert(names.includes(enabled), enabled);
  } finally {
    await client.close();
  }
});

test('query reads saved files in both rows and window modes while artifact is retired', () => {
  assert(!spec.commands.some(command => command.name === 'artifact'));
  const query = spec.commands.find(command => command.name === 'query');
  assert(
    query.schema.safeParse({ file: 'a.json', offset: 0, length: 9 }).success
  );
  assert(query.schema.safeParse({ file: 'a.json', limit: 9 }).success);
  assert(
    !query.schema.safeParse({ file: 'a.json', offset: 0, limit: 9 }).success
  );
});

test('retired commands are gone from /cli while /raw keeps engine subcommands', () => {
  const help = spawnSync(process.execPath, [bin, '/cli', '--help'], {
    encoding: 'utf8',
  });
  for (const retired of [
    'step',
    'targets',
    'group',
    'cookies',
    'dev-check',
    'artifact',
    'skill',
  ]) {
    assert(
      !new RegExp(`^\\s+${retired}\\b`, 'm').test(help.stdout + help.stderr),
      retired
    );
    assert(!Object.hasOwn(chromeCommands, retired), retired);
  }
});

test('the annotation table classifies every tool; read-only tools are idempotent, not destructive', () => {
  for (const { name, annotations } of spec.commands) {
    assert(Object.hasOwn(annotationRules, name), `${name} unclassified`);
    assert.equal(typeof annotations.readOnlyHint, 'boolean');
    if (annotations.readOnlyHint) {
      assert.equal(annotations.idempotentHint, true, name);
      assert.equal(annotations.destructiveHint, false, name);
    }
    assert(!(annotations.readOnlyHint && annotations.destructiveHint), name);
  }
  for (const name of ['helper', 'tabs', 'check'])
    assert.equal(annotationRules[name].kind, 'destructive', name);
  assert.equal(annotationRules.wait.kind, 'readOnly');
  assert.deepEqual(
    Object.keys(annotationRules).toSorted(),
    spec.commands.map(command => command.name).toSorted()
  );
});
