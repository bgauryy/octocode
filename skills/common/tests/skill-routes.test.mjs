import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { COLLECTIONS } from '../build.mjs';
import { frontmatter, labelProblems } from '../../octocode-skills/scripts/lib/frontmatter.mjs';

const root = resolve(import.meta.dirname, '../../..');
const collections = [...COLLECTIONS, 'packages/octocode-graph/skills', 'packages/octocode-browser-tools/skills'];

test('trigger labels use literal whole phrases and only the flat metadata map', () => {
  const source = '---\nname: octocode-check\ndescription: "Review SKILL.md and API design."\nmetadata:\n  other:\n    labels: "nested"\n  labels: "skill.md, API design"\n---\n';
  const header = frontmatter(source);
  assert.deepEqual(header.labels, ['skill.md', 'API design']);
  assert.deepEqual(labelProblems(header), []);
  assert.deepEqual(labelProblems({ ...header, description: 'Review SKILLXmd and API designers.' }).map(([code]) => code), ['label-description', 'label-description']);
  assert.deepEqual(labelProblems(frontmatter(source.replace('skill.md, API design', ''))).map(([code]) => code), ['label-empty']);
});

test('public skill labels and neighbors match the catalog and workflow coverage', () => {
  const base = join(root, 'skills');
  const names = readdirSync(base).filter(name => existsSync(join(base, name, 'SKILL.md')));
  const rows = readFileSync(join(base, 'README.md'), 'utf8').split('\n');
  const workflow = readFileSync(join(base, 'octocode-workflows/references/catalog.md'), 'utf8').split('## Task workflows')[1];
  for (const name of names) {
    const { description, labels, relatedSkills: neighbors } = frontmatter(readFileSync(join(base, name, 'SKILL.md'), 'utf8'));
    assert.ok(labels?.length, `${name} needs trigger labels`);
    assert.deepEqual(labelProblems({ description, labels }), [], name);
    assert.ok(neighbors?.length, `${name} needs related skills`);
    assert.equal(new Set(neighbors).size, neighbors.length, `${name} repeats a neighbor`);
    for (const target of neighbors) {
      assert.ok(names.includes(target) && target !== name, `${name} points to ${target}`);
    }
    const row = rows.find(line => line.startsWith(`| [${name}](${name}/SKILL.md)`));
    assert.ok(row, `Missing user catalog row for ${name}`);
    const cells = row.split('|');
    assert.equal(cells[3].trim(), labels.join(', '), `${name} catalog labels`);
    const links = [...(cells[4] ?? '').matchAll(/\]\(([^/]+)\/SKILL\.md\)/g)];
    assert.deepEqual(links.map(match => match[1]), neighbors, name);
    assert.ok(workflow.includes(`\`${name}\``), `Missing task workflow for ${name}`);
  }
});

test('all Octocode references and top-level scripts have direct links from their skill entry', () => {
  const missing = [];
  for (const collection of collections) {
    const base = join(root, collection);
    for (const name of readdirSync(base).filter(n => n.startsWith('octocode-'))) {
      const dir = join(base, name);
      if (!existsSync(join(dir, 'SKILL.md'))) continue;
      const text = readFileSync(join(dir, 'SKILL.md'), 'utf8')
        .replace(/<!--[^]*?-->/g, '')
        .replace(/^ {0,3}(`{3,}|~{3,})[^\n]*\n[^]*?^ {0,3}\1[ \t]*$/gm, '');
      const links = new Set([...text.matchAll(/\]\(([^)#\s]+)/g)].map(m => m[1]));
      for (const sub of ['references', 'scripts']) {
        const path = join(dir, sub);
        if (!existsSync(path)) continue;
        for (const file of readdirSync(path, { withFileTypes: true, recursive: sub === 'references' })) {
          if (!file.isFile() || file.name.startsWith('.')) continue;
          if (sub === 'scripts' && (!/\.(mjs|js|cjs|py|sh)$/.test(file.name) || file.name.includes('.test.'))) continue;
          const target = join(file.parentPath, file.name).slice(dir.length + 1).replaceAll('\\', '/');
          if (!links.has(target)) missing.push(`${name}/${target}`);
        }
      }
    }
  }
  assert.deepEqual(missing, []);
});
