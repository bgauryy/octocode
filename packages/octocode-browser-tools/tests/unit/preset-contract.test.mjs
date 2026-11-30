import test from 'node:test';
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import {
  connectStdio,
  presets,
  spec,
  annotationRules,
  toolGroups,
  withTools,
} from '../../dist/runtime.js';
import { chromeCommands } from '../../dist/engine/chrome-contract.mjs';

const bin = resolve(
  import.meta.dirname,
  '../../bin/octocode-browser-tools.mjs'
);
const HEADING = 'Permission and sensitivity:';
const REFERENCE = 'https://chromedevtools.github.io/devtools-protocol/';
// Plain words that are also tool names; they are checked in backticks only.
const GENERIC = new Set([
  'run',
  'open',
  'query',
  'check',
  'schema',
  'skill',
  'session',
  'cookies',
  'group',
  'dev-check',
]);
// Every link the text names, parsed; sentence punctuation after a link is not part of it.
const links = text =>
  new Set(
    (text.match(/https?:\/\/\S*[^\s.,;:)]/g) ?? []).map(
      link => new URL(link).href
    )
  );

for (const [name, preset] of Object.entries(presets)) {
  const names = preset.commands.map(command => command.name);
  const text = preset.instructions;
  // The plan-op cheat sheet names plan operations, which share names with tools.
  const body = text
    .slice(0, text.indexOf(HEADING))
    .split('\n')
    .filter(line => !line.startsWith('Plan ops:'))
    .join('\n');
  test(`${name}: instructions name only tools this preset exports`, () => {
    for (const absent of Object.keys(chromeCommands).filter(
      tool => !names.includes(tool)
    )) {
      assert(!body.includes(`\`${absent}\``), absent);
      if (!GENERIC.has(absent))
        assert.doesNotMatch(body, new RegExp(`(?<![\\w-])${absent}(?![\\w-])`));
    }
  });
  test(`${name}: instructions always carry the permission section`, () => {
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
  });
  test(`${name}: the CDP reference appears only with cdp and protocol`, () => {
    assert.equal(
      links(text).has(REFERENCE),
      names.includes('cdp') && names.includes('protocol')
    );
  });
  test(`${name}: the removed step tool is absent from tools/list`, async () => {
    const client = await connectStdio({
      command: process.execPath,
      args: [bin, '--mcp', '--preset', name],
    });
    try {
      const { tools } = await client.listTools();
      assert.deepEqual(
        tools.map(tool => tool.name),
        names
      );
      assert(!tools.some(tool => tool.name === 'step'));
    } finally {
      await client.close();
    }
  });
}

test('default preset holds cdp, protocol and tabs; slim holds none; full adds check; helper is opt-in via devtools', () => {
  const has = (preset, tool) =>
    preset.commands.some(command => command.name === tool);
  for (const tool of ['cdp', 'protocol', 'tabs']) {
    assert(has(presets.research, tool));
    assert(has(presets.full, tool));
    assert(!has(presets.slim, tool));
  }
  assert(has(presets.full, 'check'));
  assert(!has(presets.research, 'check') && !has(presets.slim, 'check'));
  // Plan ops, open.cookies, tabs and check cover these standalone CLI commands on MCP.
  for (const tool of [
    'snapshot',
    'screenshot',
    'targets',
    'group',
    'cookies',
    'dev-check',
  ])
    for (const preset of Object.values(presets))
      assert(!has(preset, tool), tool);
  assert(has(presets.research, 'run') && has(presets.slim, 'run'));
  assert(has(withTools('full', ['devtools']), 'helper'));
  assert(!has(presets.full, 'helper'));
  assert(!has(presets.research, 'helper'));
  assert(!has(presets.slim, 'helper'));
});

test('flow is opt-in via --tools flows: absent from default presets, present when requested', () => {
  const has = (preset, tool) =>
    preset.commands.some(command => command.name === tool);
  assert(
    !has(presets.slim, 'flow') &&
      !has(presets.research, 'flow') &&
      !has(presets.full, 'flow')
  );
  assert.deepEqual(toolGroups.flows, ['flow']);
  assert(has(withTools('full', ['flows']), 'flow'));
  assert(has(withTools('research', ['flows']), 'flow'));
  assert(has(withTools('slim', ['flow']), 'flow'));
  assert(!/\bflow\b/.test(presets.research.instructions));
});

test('artifact is on no MCP preset; query reads saved files in rows and window modes', () => {
  for (const preset of Object.values(presets))
    assert(!preset.commands.some(command => command.name === 'artifact'));
  const query = presets.slim.commands.find(command => command.name === 'query');
  assert(
    query.schema.safeParse({ file: 'a.json', offset: 0, length: 9 }).success
  );
  assert(query.schema.safeParse({ file: 'a.json', limit: 9 }).success);
  assert(
    !query.schema.safeParse({ file: 'a.json', offset: 0, limit: 9 }).success
  );
});

test('every preset exposes the tools its replies continue through', () => {
  for (const [name, preset] of Object.entries(presets))
    assert(
      preset.commands.some(command => command.name === 'query'),
      `${name} lacks query`
    );
});

test('the step command is gone from /cli', () => {
  const help = spawnSync(process.execPath, [bin, '/cli', '--help'], {
    encoding: 'utf8',
  });
  assert(!/^\s+step\b/m.test(help.stdout + help.stderr));
  assert(!Object.hasOwn(chromeCommands, 'step'));
});

test('the annotation table classifies every tool; read-only tools are idempotent, not destructive', () => {
  for (const { name, annotations } of presets.full.commands) {
    assert(Object.hasOwn(annotationRules, name), `${name} unclassified`);
    assert.equal(typeof annotations.readOnlyHint, 'boolean');
    if (annotations.readOnlyHint) {
      assert.equal(annotations.idempotentHint, true, name);
      assert.equal(annotations.destructiveHint, false, name);
    }
    assert(!(annotations.readOnlyHint && annotations.destructiveHint), name);
  }
  // helper reaches prune, api-replay and har-redact; tabs and group open and close tabs.
  for (const name of ['helper', 'group', 'tabs'])
    assert.equal(annotationRules[name].kind, 'destructive', name);
  assert.deepEqual(
    Object.keys(annotationRules).toSorted(),
    spec.commands.map(command => command.name).toSorted()
  );
});
