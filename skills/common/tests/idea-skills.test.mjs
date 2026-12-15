import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { stageSkills } from '../../../packages/octocode-mcp/scripts/stage-skills.mjs';

const skills = fileURLToPath(new URL('../../', import.meta.url));
const brainstorm = 'octocode-brainstorming';
const hypothesis = 'octocode-hypothesis';

test('option generation and experimental protocols ship independently', t => {
  const root = mkdtempSync(join(tmpdir(), 'idea-skills-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const [name, own, other, trigger] of [
    [brainstorm, 'pool-options', 'research-tree', /alternatives/],
    [hypothesis, 'research-tree', 'pool-options', /hypothes/i],
  ]) {
    const source = join(root, name, 'skills');
    const target = join(root, name, 'staged');
    cpSync(join(skills, name), join(source, name), { recursive: true });
    stageSkills(source, target);
    rmSync(source, { recursive: true });
    const dir = join(target, name);
    const entry = readFileSync(join(dir, 'SKILL.md'), 'utf8');
    const description = JSON.parse(entry.match(/^description: (.+)$/m)[1]);
    assert.match(description, trigger);
    const thinkingGuide = 'references/evolutionary-thinking.md';
    assert.ok(entry.includes(`](${thinkingGuide})`), `${name} must link its thinking guide`);
    assert.equal(
      readFileSync(join(dir, thinkingGuide), 'utf8'),
      readFileSync(join(skills, 'common', thinkingGuide), 'utf8')
    );
    const search = entry.split('## Steps')[0];
    assert.match(search, /built-in web search tool first if available and allowed/i);
    assert.match(search, /supplied-only or offline/i);
    assert.match(search, /cite primary sources/i);
    assert.match(search, /never cite an unchecked source/i);
    for (const ref of ['full-workflow', 'brief-gatherer', 'research-surfaces']) {
      assert.match(readFileSync(join(dir, 'references', `${ref}.md`), 'utf8'), /built-in web search/i);
    }
    if (name === brainstorm) assert.doesNotMatch(description, /hypothes|knowledge gap/i);
    assert.equal(existsSync(join(dir, 'scripts', `${other}.mjs`)), false);
    assert.equal(existsSync(join(dir, 'references/hypothesis-generation.md')), name === hypothesis);
    for (const { guide, mode, field, expected } of [
      { guide: 'argument-checks', mode: '--logic', field: 'counterexample', expected: { hit: false, fast: true } },
      { guide: 'strategic-thinking', mode: '--game', field: 'pureNash', expected: [['claim', 'claim']] },
    ]) {
      const guideText = readFileSync(join(dir, 'references', `${guide}.md`), 'utf8');
      const example = guideText.split('```json\n')[1].split('```')[0];
      const model = join(root, 'model.json');
      writeFileSync(model, example);
      const run = spawnSync(process.execPath, [join(dir, 'scripts/check-model.mjs'), mode, model], { cwd: dir, encoding: 'utf8' });
      assert.equal(run.status, 0, run.stderr || run.stdout);
      assert.deepEqual(JSON.parse(run.stdout)[field], expected);
    }
    for (const command of [own, 'check-model', 'search', 'read-page', 'verify-claims', 'fetch-asset', 'keys', 'render-report']) {
      const run = spawnSync(process.execPath, [join(dir, 'scripts', `${command}.mjs`), '--help'], { cwd: dir, encoding: 'utf8' });
      assert.equal(run.status, 0, `${name}/${command} ${run.stderr}`);
    }
  }
});
