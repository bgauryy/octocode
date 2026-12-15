import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { COLLECTIONS } from '../build.mjs';

const root = resolve(import.meta.dirname, '../../..');
const collections = [...COLLECTIONS, 'packages/octocode-graph/skills', 'packages/octocode-browser-tools/skills'];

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
