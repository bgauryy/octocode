import { createHash } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';
import { expect, it } from 'vitest';
import { stageSkills } from '../scripts/stage-skills.mjs';

it('stages skills cleanly and excludes local artifacts on every run', () => {
  const root = mkdtempSync(join(tmpdir(), 'octocode-skills-'));
  const source = join(root, 'source');
  const target = join(root, 'target');
  try {
    mkdirSync(join(source, 'research', '__pycache__'), { recursive: true });
    mkdirSync(join(source, 'research', 'scripts', 'tests'), {
      recursive: true,
    });
    writeFileSync(
      join(source, 'research', 'scripts', 'tests', 'run.test.mjs'),
      'test'
    );
    mkdirSync(join(target, 'removed-skill'), { recursive: true });
    writeFileSync(join(target, 'removed-skill', 'SKILL.md'), 'stale');
    writeFileSync(join(source, 'research', 'SKILL.md'), 'current');
    writeFileSync(join(source, 'research', '.env'), 'private fixture');
    writeFileSync(join(source, 'research', '.env.example'), 'example');
    mkdirSync(join(source, 'compiled', 'src'), { recursive: true });
    mkdirSync(join(source, 'compiled', 'scripts'), { recursive: true });
    writeFileSync(
      join(source, 'compiled', 'package.json'),
      JSON.stringify({ files: ['SKILL.md', 'scripts'] })
    );
    writeFileSync(join(source, 'compiled', 'SKILL.md'), 'compiled skill');
    writeFileSync(join(source, 'compiled', 'src', 'main.rs'), 'source');
    writeFileSync(join(source, 'compiled', 'scripts', 'launcher'), 'runtime');
    writeFileSync(
      join(source, 'research', '__pycache__', 'cache.pyc'),
      'cache'
    );
    mkdirSync(join(source, 'orphan-dir', 'scripts', 'lib'), {
      recursive: true,
    });
    writeFileSync(join(source, 'README.md'), 'top-level docs file');
    symlinkSync(join(source, 'research', 'SKILL.md'), join(source, 'linked'));
    execFileSync(process.execPath, [
      '--input-type=module',
      '-e',
      'const {stageSkills} = await import(process.argv[1]); stageSkills(process.argv[2], process.argv[3]);',
      resolve('scripts/stage-skills.mjs'),
      source,
      target,
    ]);
    expect(readFileSync(join(target, 'research', 'SKILL.md'), 'utf8')).toBe(
      'current'
    );
    expect(
      readFileSync(join(target, 'compiled', 'scripts', 'launcher'), 'utf8')
    ).toBe('runtime');
    expect(existsSync(join(target, 'compiled', 'SKILL.md'))).toBe(true);
    for (const path of [
      'README.md',
      'removed-skill',
      'orphan-dir',
      'linked',
      'research/.env',
      'research/.env.example',
      'research/__pycache__',
      'research/scripts/tests',
      'compiled/src',
      'compiled/package.json',
    ]) {
      expect(existsSync(join(target, path)), path).toBe(false);
    }
    expect(existsSync(join(root, '.octocode', 'tmp', 'stage-skills'))).toBe(
      false
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

it('rejects missing source, invalid package.json#files, and missing bundle entries', () => {
  const root = mkdtempSync(join(tmpdir(), 'octocode-skills-errors-'));
  const target = join(root, 'target');
  try {
    const missingSource = join(root, 'does-not-exist');
    expect(() => stageSkills(missingSource, target)).toThrow(
      `Skills source not found: ${missingSource}`
    );

    const invalidSource = join(root, 'invalid-source');
    mkdirSync(join(invalidSource, 'bad-manifest'), { recursive: true });
    writeFileSync(join(invalidSource, 'bad-manifest', 'SKILL.md'), 'skill');
    const badManifestPath = join(invalidSource, 'bad-manifest', 'package.json');
    writeFileSync(
      badManifestPath,
      JSON.stringify({ files: ['SKILL.md', '../escape'] })
    );
    expect(() => stageSkills(invalidSource, target)).toThrow(
      `Skill package files must list literal relative paths: ${badManifestPath}`
    );

    const missingEntrySource = join(root, 'missing-entry-source');
    mkdirSync(join(missingEntrySource, 'incomplete'), { recursive: true });
    writeFileSync(join(missingEntrySource, 'incomplete', 'SKILL.md'), 'skill');
    writeFileSync(
      join(missingEntrySource, 'incomplete', 'package.json'),
      JSON.stringify({ files: ['SKILL.md', 'scripts/missing.mjs'] })
    );
    expect(() => stageSkills(missingEntrySource, target)).toThrow(
      'Missing skill bundle entry: incomplete/scripts/missing.mjs. Build the skill first.'
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

it('reuses monorepo stamp on warm runs and invalidates on source or target drift', () => {
  const root = mkdtempSync(join(tmpdir(), 'octocode-skills-stamp-'));
  const source = join(root, 'skills');
  const target = join(root, 'target');
  const stampPath = join(
    root,
    '.octocode',
    'tmp',
    'stage-skills',
    `${createHash('sha256').update(resolve(target)).digest('hex').slice(0, 16)}.json`
  );
  try {
    mkdirSync(join(source, 'common'), { recursive: true });
    writeFileSync(join(source, 'common', 'build.mjs'), '// monorepo marker\n');
    mkdirSync(join(source, 'alpha'), { recursive: true });
    writeFileSync(join(source, 'alpha', 'SKILL.md'), 'alpha v1');

    // Cold run writes target and stamp under <root>/.octocode/tmp/stage-skills/
    stageSkills(source, target);
    expect(readFileSync(join(target, 'alpha', 'SKILL.md'), 'utf8')).toBe(
      'alpha v1'
    );
    expect(existsSync(stampPath)).toBe(true);
    const firstStamp = JSON.parse(readFileSync(stampPath, 'utf8')) as {
      inputDigest: string;
      targetDigest: string;
    };
    expect(firstStamp.inputDigest).toMatch(/^[a-f0-9]{64}$/);
    expect(firstStamp.targetDigest).toMatch(/^[a-f0-9]{64}$/);
    const stagedBefore = statSync(join(target, 'alpha', 'SKILL.md'));

    // Warm run hits the stamp and leaves target untouched
    stageSkills(source, target);
    const stagedAfterWarm = statSync(join(target, 'alpha', 'SKILL.md'));
    expect(stagedAfterWarm.ino).toBe(stagedBefore.ino);
    expect(stagedAfterWarm.mtimeMs).toBe(stagedBefore.mtimeMs);

    // Modifying a source SKILL.md invalidates inputDigest and updates target
    writeFileSync(join(source, 'alpha', 'SKILL.md'), 'alpha v2 updated');
    stageSkills(source, target);
    expect(readFileSync(join(target, 'alpha', 'SKILL.md'), 'utf8')).toBe(
      'alpha v2 updated'
    );
    const secondStamp = JSON.parse(readFileSync(stampPath, 'utf8')) as {
      inputDigest: string;
      targetDigest: string;
    };
    expect(secondStamp.inputDigest).not.toBe(firstStamp.inputDigest);

    // Injecting a stale file and an empty stale directory into target invalidates targetDigest
    mkdirSync(join(target, 'removed-skill'), { recursive: true });
    writeFileSync(join(target, 'removed-skill', 'SKILL.md'), 'stale');
    mkdirSync(join(target, 'empty-stale-dir'), { recursive: true });
    stageSkills(source, target);
    expect(existsSync(join(target, 'removed-skill'))).toBe(false);
    expect(existsSync(join(target, 'empty-stale-dir'))).toBe(false);
    expect(readFileSync(join(target, 'alpha', 'SKILL.md'), 'utf8')).toBe(
      'alpha v2 updated'
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
