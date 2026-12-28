import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync, writeFileSync, mkdirSync, rmSync, existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { stageSkills, skillRoots, PACKAGE_SKILLS } from '../../../packages/octocode-mcp/scripts/stage-skills.mjs';

test('every installed report skill renders, discovers and rejects invalid reports from an unrelated working directory', t => {
  const root = mkdtempSync(join(tmpdir(), 'installed-reports-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const installed = join(root, 'installed');
  stageSkills(resolve(import.meta.dirname, '../..'), installed);
  assert.equal(existsSync(join(installed, 'common')), false);
  const consumers = readdirSync(installed).filter(name => existsSync(join(installed, name, 'scripts/render-report.mjs')));
  assert.ok(consumers.length > 0);
  for (const name of consumers) {
    const contract = JSON.parse(readFileSync(join(installed, name, 'output.md'), 'utf8').match(/<!-- report-contract (.*?) -->/)[1]);
    const folder = join(root, '.octocode', name);
    mkdirSync(folder, { recursive: true });
    const smokeFile = `${new Date().toLocaleDateString('en-CA')}-smoke.md`;
    const input = join(folder, smokeFile), out = join(folder, 'smoke.html');
    const sections = [...contract.required, ...contract.anyOf.map(group => group[0])];
    const content = `---\nstatus: ${contract.statuses[0]}\nquestion: Does the installed output pipeline work?\n---\n# ${name}\n\nSynthetic pipeline fixture; not a domain-workflow result.\n\n${sections.map(h => `## ${h}\n\nFixture evidence.\n`).join('\n')}\n\`\`\`mermaid\nflowchart LR\nA[Markdown] --> B[HTML]\n\`\`\`\n`;
    const invoke = args => spawnSync(process.execPath, [join(installed, name, 'scripts/render-report.mjs'), ...args], { cwd: root, encoding: 'utf8', timeout: 15000 });
    writeFileSync(input, content);
    const filesBefore = readdirSync(folder).sort();
    const check = invoke([input, '--check', '--json']);
    assert.equal(check.status, 0, check.stderr || check.stdout);
    assert.deepEqual(readdirSync(folder).sort(), filesBefore, `${name}: Markdown validation created files`);
    assert.equal(readFileSync(input, 'utf8'), content, `${name}: Markdown validation changed the source`);
    const render = invoke([input, '--out', out, '--json', '--strict']);
    assert.equal(render.status, 0, `${name}: ${render.stderr || render.stdout}`);
    assert.equal(JSON.parse(render.stdout).render, 'unverified');
    const html = readFileSync(out, 'utf8');
    assert.ok(html.includes('id="verify-render"'), name);
    const listing = invoke([folder, '--manifest', '--all']);
    assert.equal(listing.status, 0, name);
    assert.ok(listing.stdout.includes(smokeFile), name);
    writeFileSync(input, content.replace(/^status: .*$/m, 'status: __outside_contract__'));
    assert.equal(invoke([input, '--out', out, '--json', '--strict']).status, 2, name);
    const custom = join(root, 'custom.md');
    writeFileSync(custom, readFileSync(input));
    assert.equal(invoke([custom, '--out', out, '--json', '--strict']).status, 2, name);
    assert.equal(readFileSync(out, 'utf8'), html, `${name}: invalid input overwrote valid HTML`);
  }
  const modules = consumers.map(name => join(installed, name, 'scripts/lib/report/render.mjs'));
  const original = readFileSync(modules[0]);
  writeFileSync(modules[0], '// local customization');
  for (const file of modules.slice(1)) assert.deepEqual(readFileSync(file), original);
});

test('a package-owned skill stages beside the public ones, self-contained and without shared bundles', t => {
  const root = mkdtempSync(join(tmpdir(), 'package-skill-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const installed = join(root, 'installed');
  stageSkills(resolve(import.meta.dirname, '../..'), installed);
  for (const dir of PACKAGE_SKILLS)
    for (const name of readdirSync(resolve(import.meta.dirname, '../../..', dir))) {
      const staged = join(installed, name);
      assert.ok(existsSync(join(staged, 'SKILL.md')), `${name} is staged`);
      const source = resolve(import.meta.dirname, '../../..', dir, name);
      const scripts = skillDir => existsSync(join(skillDir, 'scripts'))
        ? readdirSync(join(skillDir, 'scripts'), { recursive: true, encoding: 'utf8' }).sort()
        : [];
      assert.deepEqual(scripts(staged), scripts(source), `${name} stages exactly its own scripts`);
      for (const file of scripts(source).filter(path => path.endsWith('.mjs'))) {
        assert.deepEqual(readFileSync(join(staged, 'scripts', file)), readFileSync(join(source, 'scripts', file)));
      }
      for (const file of readdirSync(staged, { recursive: true, encoding: 'utf8' }).filter(f => f.endsWith('.md')))
        for (const [, target = ''] of readFileSync(join(staged, file), 'utf8').matchAll(/\]\(((?!https?:|#)[^)#]+)/g))
          assert.ok(existsSync(join(staged, file, '..', target)), `${name}/${file} links ${target}`);
    }
});

test('the catalog covers every bundled skill and points to its canonical entry', t => {
  const source = resolve(import.meta.dirname, '../..');
  const root = mkdtempSync(join(tmpdir(), 'skill-catalog-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const installed = join(root, 'installed');
  stageSkills(source, installed);
  const catalog = readFileSync(join(source, 'README.md'), 'utf8');
  const entries = [...catalog.matchAll(/^\| \[(octocode-[\w-]+)\]\(([^)]+\/SKILL\.md)\)/gm)];
  const bundled = readdirSync(installed).sort();
  const listed = [];
  for (const [, name, target] of entries) {
    const entry = resolve(source, target);
    assert.ok(existsSync(entry), target);
    const body = readFileSync(entry, 'utf8');
    assert.ok(body.split('\n').includes(`name: ${name}`), target);
    // Package-owned skills may be listed but installed separately.
    if (!skillRoots(source).some(base => resolve(base, name, 'SKILL.md') === entry)) continue;
    listed.push(name);
    assert.equal(readFileSync(join(installed, name, 'SKILL.md'), 'utf8'), body, name);
  }
  assert.deepEqual(listed.sort(), bundled);
});

test('staged Browser Tools reports validate in a mixed library without a private renderer', t => {
  const root = mkdtempSync(join(tmpdir(), 'browser-library-'));
  t.after(() => rmSync(root, {recursive:true,force:true}));
  const installed = join(root,'installed');
  stageSkills(resolve(import.meta.dirname, '../..'), installed);
  const script = join(installed,'octocode-skills/scripts/render-report.mjs');
  const folder = join(root,'.octocode','octocode-browser-tools');
  mkdirSync(folder,{recursive:true});
  const file = join(folder, `${new Date().toLocaleDateString('en-CA')}-run.md`);
  const report = '---\nstatus: Pass\nquestion: Loaded?\n---\n# Session\n\n## Finding\n\nIt loaded.\n\n## Steps\n\nOpened page.\n\n## Gaps\n\nNone.';
  const run = () => spawnSync(process.execPath,[script,join(root,'.octocode'),'--strict','--json','--out',join(root,'library.html')],{encoding:'utf8'});
  writeFileSync(file,report);
  const good = run();
  assert.equal(good.status,0,good.stderr);
  writeFileSync(file,report.replace('## Gaps','## Notes'));
  assert.equal(run().status,2);
});
