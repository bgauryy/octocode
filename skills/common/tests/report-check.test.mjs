import test from 'node:test';
import assert from 'node:assert/strict';
import { cpSync, mkdtempSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';

// Paths from this file, so the test runs from the repo root or its package.
const skillsRoot = resolve(import.meta.dirname, '../..');
const renderer = resolve(skillsRoot, 'common/scripts/render-report.mjs');
const today = new Date().toLocaleDateString('en-CA');
const listing = (dir) => readdirSync(dir, { recursive: true }).sort();

function workspace(t) {
  const root = mkdtempSync(join(tmpdir(), 'report-check-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

const report = (status, sections) => `---\nstatus: ${status}\nquestion: Q?\n---\n# Report\n\nAnswer.\n\n${sections.map((h) => `## ${h}\n\nEvidence.\n`).join('\n')}`;
const check = (script, file, root, ...extra) => spawnSync(process.execPath, [script, file, '--check', '--workspace', root, ...extra], { encoding: 'utf8' });

for (const entry of readdirSync(skillsRoot)) {
  let source;
  try { source = readFileSync(join(skillsRoot, entry, 'output.md'), 'utf8'); } catch { continue; }
  const match = source.match(/<!-- report-contract ([\s\S]*?) -->/);
  if (!match) continue;
  const contract = JSON.parse(match[1]);
  test(`${entry}: --check passes a contract-shaped report and rejects status, missing and out-of-order sections, writing nothing`, (t) => {
    const root = workspace(t), dir = join(root, '.octocode', entry), file = join(dir, `${today}-report.md`);
    mkdirSync(dir, { recursive: true });
    const sections = [...contract.required, ...contract.anyOf.map((g) => g[0])];
    writeFileSync(file, report(contract.statuses[0], sections));
    const before = listing(root);
    const passed = check(renderer, file, root, '--json');
    assert.equal(passed.status, 0, passed.stdout);
    assert.deepEqual(JSON.parse(passed.stdout), { validation: 'passed', files: 1, skills: [entry] });
    assert.deepEqual(listing(root), before, '--check writes no file');

    writeFileSync(file, report('__outside_contract__', sections));
    const status = check(renderer, file, root, '--json');
    assert.equal(status.status, 2);
    assert.ok(JSON.parse(status.stdout).warnings.some((w) => w.includes('__outside_contract__')));

    for (const missing of contract.required) {
      writeFileSync(file, report(contract.statuses[0], sections.filter((h) => h !== missing)));
      const run = check(renderer, file, root);
      assert.equal(run.status, 2, missing);
      assert.match(run.stdout, new RegExp(`^violation: .*## ${missing.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`, 'm'));
    }
    if (contract.required.length > 1) {
      writeFileSync(file, report(contract.statuses[0], [...contract.required].reverse()));
      const run = check(renderer, file, root, '--json');
      assert.equal(run.status, 2);
      assert.ok(JSON.parse(run.stdout).warnings.some((w) => /out of order/.test(w)));
    }
    assert.deepEqual(listing(root), before, 'a failed --check writes no file');
  });
}

test('a report saved outside .octocode/ answers to the skill whose script runs; one with no owner fails', (t) => {
  const root = workspace(t);
  // An installed copy: the renderer beside its own skill's output.md.
  const skill = join(root, 'skills', 'octocode-research');
  mkdirSync(skill, { recursive: true });
  cpSync(resolve(skillsRoot, 'common/scripts'), join(skill, 'scripts'), { recursive: true });
  writeFileSync(join(skill, 'output.md'), '<!-- report-contract {"statuses":["Confirmed"],"required":["Answer","Gaps"],"anyOf":[]} -->\n');
  const installed = join(skill, 'scripts', 'render-report.mjs');
  mkdirSync(join(root, 'docs'));
  const file = join(root, 'docs', 'answer.md');
  writeFileSync(file, report('Confirmed', ['Answer', 'Gaps']));
  const passed = check(installed, file, root, '--json');
  assert.equal(passed.status, 0, passed.stdout);
  assert.deepEqual(JSON.parse(passed.stdout).skills, ['octocode-research']);
  writeFileSync(file, report('Confirmed', ['Gaps', 'Answer']));
  assert.match(check(installed, file, root).stdout, /^violation: docs\/answer\.md: required sections are out of order/m);
  // skills/common belongs to no report skill, so it cannot check a report saved outside .octocode/.
  const orphan = check(renderer, file, root, '--json');
  assert.equal(orphan.status, 2);
  assert.match(JSON.parse(orphan.stdout).warnings[0], /no report skill owns this file/);
});

test('--check refuses output options and missing files with exit 1', (t) => {
  const root = workspace(t), file = join(root, 'r.md');
  writeFileSync(file, '# R\n');
  for (const extra of [['--out', join(root, 'r.html')], ['--manifest'], ['--open']]) {
    const run = check(renderer, file, root, ...extra);
    assert.equal(run.status, 1, extra.join(' '));
    assert.match(run.stderr, /--check writes nothing/);
  }
  assert.equal(check(renderer, join(root, 'missing.md'), root).status, 1);
  assert.deepEqual(readdirSync(root), ['r.md']);
});

test('custom strict render checks the same contract as --check, preserving the last good output', t => {
  const root = workspace(t);
  const script = resolve(skillsRoot, 'octocode-engineer/scripts/render-report.mjs');
  const input = join(root, 'review.md'), out = join(root, 'review.html');
  const valid = report('Done', ['Findings', 'Decision', 'Checks']);
  const run = () => spawnSync(process.execPath, [script, input, '--workspace', root, '--strict', '--out', out, '--json'], {encoding:'utf8'});
  writeFileSync(input, valid);
  assert.equal(run().status, 0);
  const saved = readFileSync(out);
  for (const bad of [valid.replace('Done','Invalid'), valid.replace('# Report',''), valid.replace('Answer.',''),
      valid.replace('Evidence.', '<!-- fill me -->'), valid.replace('Evidence.', '### Empty'),
      valid.replace('## Findings','~~~md\n## Findings'), valid.replace('## Checks','<!--\n## Checks\n-->')]) {
    writeFileSync(input, bad);
    const result = run();
    assert.equal(result.status, 2, bad);
    assert.deepEqual(JSON.parse(result.stderr).warnings, JSON.parse(check(script, input, root, '--json').stdout).warnings);
    assert.deepEqual(readFileSync(out), saved);
  }
});

test('skill ownership stops at workspace boundaries and ignores scratch ancestors', async t => {
  const {buildManifest} = await import('../scripts/lib/report/render.mjs');
  const tmp = workspace(t), dir = join(tmp,'.octocode','tmp','octocode-skills','demo');
  mkdirSync(dir, {recursive:true});
  const file = join(dir,'ordinary.md');
  writeFileSync(file, '# Guide\n\nAn ordinary guide.');
  for (const root of [tmp, dir]) {
    const [entry] = buildManifest(file,{workspace: root}).documents;
    assert.equal(entry.kind, null);
    assert.equal(entry.skill, null);
  }
});

test('custom reports in a workspace tmp directory use the invoking contract', t => {
  const root = workspace(t), dir = join(root, 'tmp');
  mkdirSync(dir);
  const file = join(dir, 'answer.md');
  const owner = join(skillsRoot,'octocode-engineer/scripts/render-report.mjs');
  writeFileSync(file, report('Done', ['Findings','Decision','Checks']));
  assert.equal(check(owner, file, root).status, 0);
  writeFileSync(file, readFileSync(file,'utf8').replace('Done','Wrong'));
  assert.match(check(owner, file, root).stdout, /"Wrong" is not one of/);
});

test('the capture path must be a directory and validation never resolves display-only links', async t => {
  const fs = (await import('node:fs')).default;
  const {checkReports} = await import('../scripts/lib/report/render.mjs');
  const root = workspace(t), dir = join(root,'.octocode','octocode-skills');
  mkdirSync(dir, {recursive:true});
  const file = join(dir, `${today}-test.md`), ref = join(root,'ref.md');
  writeFileSync(ref, '# Example');
  const body = report('Ready',['Changes','Unchecked']).replace('question:', 'captures: ref.md\nquestion:');
  writeFileSync(file, `${body}\n[Evidence](../../ref.md#example)`);
  const read = t.mock.method(fs, 'readFileSync');
  const result = checkReports(file,{workspace:root});
  assert.equal(read.mock.calls.filter(c => c.arguments[0] === ref).length, 0);
  assert.equal(result.validation, 'failed');
  assert.match(result.warnings.join(' '), /captures.*directory/);
});
