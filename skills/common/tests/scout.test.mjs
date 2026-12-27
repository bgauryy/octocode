import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { sharedAssets } from '../build.mjs';

const skills = resolve(import.meta.dirname, '../..');
const guide = 'references/scout.md';
const read = path => readFileSync(join(skills, path), 'utf8');

test('scouting guide routes each published tool once and only accepts declared sources', () => {
  const { tools } = JSON.parse(read('../packages/octocode-config/contract/cli-presentation.json'));
  const { inputSchema } = tools.find(t => t.name === 'clasify').mcp;
  const sources = inputSchema.properties.queries.items.properties.source.properties.tool.enum;
  const section = read('../docs/OCTOCODE_CLASIFY.md').split('## Scout by tool\n')[1].split('\n## ')[0];
  const routes = section.split('\n').filter(line => line.startsWith('| `')).flatMap(line => {
    const [, names, mode] = line.split('|');
    return [...names.matchAll(/`(\w+)`/g)]
      .map(([, name]) => name).filter(name => tools.some(t => t.name === name))
      .map(name => ({ name, direct: !mode.includes('Indirect') }));
  });
  assert.deepEqual(routes.map(t => t.name).sort(), tools.map(t => t.name).sort());
  assert.deepEqual(routes.filter(t => t.direct).map(t => t.name).sort(), [...sources].sort());
});

test('active workflows ship the scout directly or keep private records local', () => {
  const missing = [];
  for (const name of readdirSync(skills)) {
    const dir = join(skills, name);
    if (!existsSync(join(dir, 'SKILL.md'))) continue;
    const entry = read(join(name, 'SKILL.md'));
    if (name === 'octocode-agentic-simulator') continue; // Retired.
    if (['octocode-learning', 'octocode-messages-proxy'].includes(name)) {
      assert.ok(!sharedAssets(dir).has(guide), name);
      continue;
    }
    if (!entry.includes(`](${guide})`) || !sharedAssets(dir).has(guide)) missing.push(name);
  }
  assert.deepEqual(missing, []);
});

test('every execution pattern pairs an optional scout with its own acceptance check', () => {
  const catalog = read('octocode-workflows/references/catalog.md');
  const section = catalog.split('## Execution patterns')[1].split('## Task workflows')[0];
  const [header, , ...rows] = section.split('\n').filter(line => line.startsWith('|'));
  const columns = header.split('|').map(cell => cell.trim());
  const scout = columns.indexOf('Optional scout');
  const done = columns.indexOf('Done when');
  assert.ok(scout > 0 && done > 0 && rows.length);
  for (const row of rows) {
    const cells = row.split('|').map(cell => cell.trim());
    assert.equal(cells.length, columns.length, row);
    assert.ok(cells[scout] && cells[done], row);
  }
});

test('standalone scout examples preview before sending evidence', () => {
  const examples = [...read(join('common', guide)).matchAll(/```json\n([\s\S]*?)\n```/g)];
  assert.ok(examples.length);
  for (const [, json] of examples) {
    const { queries } = JSON.parse(json);
    assert.ok(queries.length);
    for (const query of queries) {
      assert.equal(query.preview, true);
      assert.ok(Number.isSafeInteger(query.maxRequests) && query.maxRequests > 0);
    }
  }
});
