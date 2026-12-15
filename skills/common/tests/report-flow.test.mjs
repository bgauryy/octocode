import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { buildReport, manifestPage } from '../scripts/lib/report/render.mjs';
// Paths from this file, so the test runs from the repo root or its package.
const skillsRoot = resolve(import.meta.dirname, '../..');
const renderer = resolve(skillsRoot, 'common/scripts/render-report.mjs');
function workspace(t) { const root=mkdtempSync(join(tmpdir(),'report-flow-'));t.after(()=>rmSync(root,{recursive:true,force:true}));return root; }
const today = new Date().toLocaleDateString('en-CA');
for (const entry of readdirSync(skillsRoot)) {
  let source;try {source=readFileSync(join(skillsRoot,entry,'output.md'),'utf8');}catch {continue;}
  const match=source.match(/<!-- report-contract ([\s\S]*?) -->/);if(!match) continue;
  const contract=JSON.parse(match[1]);
  test(`${entry}: explicit contract rejects missing sections, including headings inside fences`,t=>{
    const documented = source.match(/Accepted `status` values: ([^\n]+)/)?.[1] ?? '';
    assert.deepEqual([...documented.matchAll(/`([^`]+)`/g)].map(status=>status[1]),contract.statuses);
    const root=workspace(t),dir=join(root,'.octocode',entry);mkdirSync(dir,{recursive:true});const file=join(dir,`${today}-report.md`);
    const sections=[...contract.required,...contract.anyOf.map(g=>g[0])];
    const header=`---\nstatus: ${contract.statuses[0]}\nquestion: Q?\n---\n# Report\n\nAnswer.\n\n`;
    writeFileSync(file,header+sections.map(h=>`## ${h}\n\nEvidence.\n`).join('\n'));
    assert.deepEqual(buildReport(file,{workspace:root}).warnings,[]);
    for (const heading of sections) {
      writeFileSync(file,`${header+sections.filter(h=>h!==heading).map(h=>`## ${h}\n\nEvidence.\n`).join('\n')}\n\n\`\`\`md\n## ${heading}\n\`\`\`\n`);
      assert.ok(buildReport(file,{workspace:root}).warnings.some(w=>w.includes(`## ${heading}`)),heading);
    }
  });
}
test('compact discovery pages reach all matches once and full output is explicit',t=>{
  const root=workspace(t);for(let i=0;i<27;i++)writeFileSync(join(root,`${i}.md`),`# Topic ${i}\n\nContent.`);
  const first=manifestPage(root), second=manifestPage(root,{offset:20});
  assert.equal(first.count,20);assert.equal(second.count,7);assert.equal(first.total,27);assert.equal(second.next,null);
  assert.equal(new Set([...first.documents,...second.documents].map(d=>d.path)).size,27);
  assert.deepEqual(first.next,[root,'--manifest','--limit','20','--offset','20']);
  assert.equal(first.documents[0].headings,undefined);
  assert.equal(manifestPage(root,{all:true}).documents.length,27);
  assert.equal(manifestPage(root,{query:'Topic 26'}).count,1);
});
test('strict CLI refuses bad data without replacing an older artifact and marks successful generation unverified',t=>{
  const root=workspace(t),md=join(root,'input.md'),html=join(root,'report.html');writeFileSync(html,'previous artifact');
  writeFileSync(md,'# Broken\n\n```chart\n{}\n```');
  const run=()=>spawnSync(process.execPath,[renderer,md,'--out',html,'--json','--strict'],{encoding:'utf8'});
  assert.equal(run().status,2);assert.equal(readFileSync(html,'utf8'),'previous artifact');
  writeFileSync(md,'# Valid\n\nContent.');const valid=run();assert.equal(valid.status,0);assert.equal(JSON.parse(valid.stdout).render,'unverified');
  const page=readFileSync(html,'utf8');assert.ok(page.includes('id="verify-render"'));assert.ok(!page.includes('class="meta-item"'));
});
test('value options reject missing values and following flags before writing',t=>{
  const root=workspace(t),md=join(root,'input.md');writeFileSync(md,'# Valid\n\nContent.');
  for (const option of ['--out','--title','--workspace']) {
    for (const suffix of [[],['--json'],['-h']]) {
      const run=spawnSync(process.execPath,[renderer,md,option,...suffix],{cwd:root,encoding:'utf8'});
      assert.equal(run.status,1,`${option} ${suffix.join(' ')}`);
      assert.match(run.stderr,new RegExp(`${option} requires a value`));
      assert.deepEqual(readdirSync(root),['input.md']);
    }
  }
  const html=join(root,'custom.html');
  const valid=spawnSync(process.execPath,[renderer,md,'--title','Custom title','--workspace',root,'--out',html,'--json'],{cwd:root,encoding:'utf8'});
  assert.equal(valid.status,0,valid.stderr);
  assert.equal(JSON.parse(valid.stdout).out,html);
  assert.match(readFileSync(html,'utf8'),/<title>Custom title<\/title>/);
});

test('--open starts the platform opener with the page as its one argument and no shell', async () => {
  const { openCommand } = await import('../scripts/render-report.mjs');
  const page = 'C:\\Users\\a & b\\.octocode\\x"%PATH%".html';
  for (const platform of ['darwin', 'win32', 'linux']) {
    const [command, args] = openCommand(platform, page);
    assert.deepEqual(args, [page], platform);
    assert.ok(!/^(cmd|sh|bash|powershell|pwsh)(\.exe)?$/i.test(command), `${platform} opens without a shell`);
  }
});

test('simple pages omit diagram and widget libraries while a mixed folder keeps both', t => {
  const root = workspace(t), md = join(root, 'simple.md');
  writeFileSync(md, '# Title\n\nText.');
  assert.ok(!buildReport(md).html.includes('cdn.jsdelivr.net'));
  writeFileSync(join(root,'visuals.md'), '# Charts\n\n```mermaid\nflowchart LR\nA-->B\n```\n\n```chart\n{}\n```');
  const {html} = buildReport(root);
  assert.match(html, /mermaid@/);
  assert.match(html, /echarts@/);
});

test('render cannot replace a Markdown input directly or through a link', async t => {
  const { linkSync, symlinkSync } = await import('node:fs');
  const root = workspace(t), file = join(root, 'input.md'), source = '# Important\n\nKeep me.';
  const alias = join(root, 'symlink.html'), hard = join(root, 'hard.html');
  writeFileSync(file, source);
  symlinkSync(file, alias);
  linkSync(file, hard);
  for (const [input, out] of [[file, file], [root, alias], [file, hard]]) {
    const run = spawnSync(process.execPath, [renderer, input, '--out', out], {encoding:'utf8'});
    assert.equal(run.status, 1);
    assert.match(run.stderr, /Markdown input/);
    assert.equal(readFileSync(file, 'utf8'), source);
  }
});

test('compact listing skips reading linked Markdown and agrees with the full catalog', async t => {
  const fs = (await import('node:fs')).default;
  const root = workspace(t), doc = join(root, 'doc.md'), ref = join(root, 'linked.md');
  writeFileSync(ref, '# Example');
  writeFileSync(doc, '# Title\n\n[Read more](linked.md#example)');
  const read = t.mock.method(fs, 'readFileSync');
  const summary = manifestPage(doc, {workspace:root});
  assert.equal(read.mock.calls.filter(c => c.arguments[0] === ref).length, 0);
  const full = manifestPage(doc, {workspace:root, all:true}).documents[0];
  assert.equal(full.codeRefs[0].line, 1);
  const {path,title,status,question} = full;
  assert.deepEqual(summary.documents, [{path,title,status,question}]);
});
