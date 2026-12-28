import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const scriptPath = (name) => fileURLToPath(new URL(`../${name}`, import.meta.url));

test('skill-review.mjs self-test passes', () => {
  const res = spawnSync(process.execPath, [scriptPath('skill-review.mjs'), '--self-test'], { encoding: 'utf8' });
  assert.equal(res.status, 0, `${res.stdout}${res.stderr}`);
  assert.match(res.stdout, /PASS skill-review-self-test/);
});

test('skill-sync.mjs self-test passes', () => {
  const res = spawnSync(process.execPath, [scriptPath('skill-sync.mjs'), '--self-test'], { encoding: 'utf8' });
  assert.equal(res.status, 0, `${res.stdout}${res.stderr}`);
  assert.equal(JSON.parse(res.stdout).ok, true);
});

test('route map finds shortest paths, separates script execution and reports cycles without a route', async t => {
  const { mkdirSync, writeFileSync, mkdtempSync, rmSync } = await import('node:fs');
  const { join } = await import('node:path');
  const { tmpdir } = await import('node:os');
  const temp = mkdtempSync(join(tmpdir(), 'routes-'));
  t.after(() => rmSync(temp, { recursive: true, force: true }));
  const root = join(temp, 'sample');
  for (const dir of ['scripts', 'references']) mkdirSync(join(root, dir), {recursive:true});
  const write = (path, text) => writeFileSync(join(root, path), text);
  write('SKILL.md', '---\nname: sample\ndescription: "Check the graph."\n---\n# Start\n[Quick](references/a.md) [Again](references/a.md#quick) [Long](references/b.md) <!-- [Hidden](references/unseen.md) -->');
  write('references/a.md', '# Quick\n[Run](../scripts/go.mjs) [Return](../SKILL.md)\nUse `node <skill-folder>/scripts/go.mjs --help`.');
  write('references/b.md', '[Next](c.md)');
  write('references/c.md', '[Run](../scripts/go.mjs)');
  write('references/unseen.md', '[Self](unseen.md)');
  write('scripts/go.mjs', 'console.log("--help"); // references/unseen.md');
  const run = spawnSync(process.execPath, [scriptPath('skill-review.mjs'), root, '--routes', '--json'], {encoding:'utf8'});
  assert.equal(run.status, 0, run.stderr);
  const {routes, findings} = JSON.parse(run.stdout).results[0];
  assert.deepEqual(routes['scripts/go.mjs'], ['SKILL.md', 'references/a.md', 'scripts/go.mjs']);
  assert.deepEqual(routes['references/a.md'], ['SKILL.md','references/a.md']);
  assert.equal(routes['references/unseen.md'], null);
  assert.equal(findings.filter(f => f.code === 'unrouted-resource').length, 1);
  write('references/b.md', '[Bad](a.md#100%wrong)');
  const invalid = spawnSync(process.execPath, [scriptPath('skill-review.mjs'), root, '--json'], { encoding: 'utf8' });
  assert.equal(invalid.status, 1);
  const [review] = JSON.parse(invalid.stdout).results;
  assert.ok(review.findings.some(f => f.code === 'missing-anchor'));
  assert.equal('routes' in review, false);
});
