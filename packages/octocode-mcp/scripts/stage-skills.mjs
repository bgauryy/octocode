import { createHash } from 'node:crypto';
import {
  constants,
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { buildSync } from 'esbuild';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { threadId } from 'node:worker_threads';
import { build as buildCommon } from '../../../skills/common/build.mjs';

const EXCLUDED = new Set([
  '__pycache__',
  'coverage',
  'dist',
  'node_modules',
  'out',
  'target',
  'tests',
  'Thumbs.db',
  'npm-debug.log',
  'yarn-error.log',
]);

/**
 * Skills owned by the package whose tool they guide, as repo-root-relative folders that each hold
 * `<skill>/SKILL.md`. They are self-contained (no shared bundles) and stage beside the `skills/` ones.
 */
export const PACKAGE_SKILLS = ['packages/octocode-browser-tools/skills'];

/** Every folder staging reads skills from: `source`, then the package skills beside it. */
export function skillRoots(source) {
  const root = resolve(source, '..');
  // A root without a package skill (a synthetic checkout in tests) stages only its own skills.
  return [
    source,
    ...PACKAGE_SKILLS.map(dir => join(root, dir)).filter(existsSync),
  ];
}

/** The only skill staging path used by build and prepack. */
export function stageSkills(source, target) {
  if (!existsSync(source))
    throw new Error(`Skills source not found: ${source}`);
  const root = resolve(source, '..');
  const isMonorepoLayout = existsSync(
    join(root, 'skills', 'common', 'build.mjs')
  );
  const stampPath = isMonorepoLayout
    ? join(
        root,
        '.octocode',
        'tmp',
        'stage-skills',
        `${createHash('sha256').update(resolve(target)).digest('hex').slice(0, 16)}.json`
      )
    : null;

  if (
    stampPath &&
    lstatSync(target, { throwIfNoEntry: false })?.isDirectory()
  ) {
    const saved = readStamp(stampPath);
    if (
      saved &&
      saved.inputDigest === computeInputDigest(root, source) &&
      saved.targetDigest === computeTargetDigest(target)
    ) {
      return;
    }
  }

  const { reportDirs } = buildCommon({ root });
  rmSync(target, { recursive: true, force: true });
  copyInto(source, target);
  compactReports(
    reportDirs
      .filter(dir => resolve(dir, '..') === resolve(source))
      .map(dir => resolve(target, basename(dir), 'scripts/lib/report'))
      .filter(existsSync)
  );
  for (const base of skillRoots(source).slice(1)) copyInto(base, target);

  if (stampPath) {
    writeStamp(stampPath, {
      inputDigest: computeInputDigest(root, source),
      targetDigest: computeTargetDigest(target),
    });
  }
}

// All managed copies share one source. Compile once, keeping relative imports
// for the CLI, skill review and sync, self-tests and the RFC tracer.
function compactReports(dirs) {
  if (!dirs.length) return;
  const { outputFiles, metafile } = buildSync({
    absWorkingDir: dirs[0],
    entryPoints: [
      'render.mjs',
      'scratch.mjs',
      'self-test.mjs',
      'markdown.mjs',
      'workspace.mjs',
    ],
    platform: 'node',
    target: 'node24',
    format: 'esm',
    charset: 'utf8',
    bundle: true,
    splitting: true,
    minify: true,
    outdir: 'out',
    outExtension: { '.js': '.mjs' },
    metafile: true,
    write: false,
  });
  const outputs = new Set(outputFiles.map(file => basename(file.path)));
  // Preserve any authored files alongside the renderer and imports outside it.
  const folded = Object.keys(metafile.inputs).filter(
    file => basename(file) === file && !outputs.has(file)
  );
  for (const dir of dirs) {
    for (const file of folded) rmSync(join(dir, file));
    // Allow copy-on-write sharing where supported. Each skill stays independently editable.
    for (const file of outputFiles) {
      const name = basename(file.path);
      if (dir === dirs[0]) writeFileSync(join(dir, name), file.contents);
      else
        copyFileSync(
          join(dirs[0], name),
          join(dir, name),
          constants.COPYFILE_FICLONE
        );
    }
  }
}

function readStamp(stampPath) {
  if (!existsSync(stampPath)) return null;
  try {
    const parsed = JSON.parse(readFileSync(stampPath, 'utf8'));
    if (
      parsed &&
      typeof parsed.inputDigest === 'string' &&
      typeof parsed.targetDigest === 'string'
    ) {
      return parsed;
    }
  } catch {
    // Corrupt or partial stamp triggers a full re-stage.
  }
  return null;
}

function writeStamp(stampPath, stamp) {
  mkdirSync(dirname(stampPath), { recursive: true });
  const tmpPath = `${stampPath}.${process.pid}.${threadId}.tmp`;
  writeFileSync(tmpPath, `${JSON.stringify(stamp)}\n`);
  renameSync(tmpPath, stampPath);
}

function hashTree(hash, rootDir, prefix, { ignoreExcluded }) {
  const stack = [{ dir: rootDir, rel: '' }];
  while (stack.length) {
    const { dir, rel } = stack.pop();
    const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
      a.name < b.name ? -1 : a.name > b.name ? 1 : 0
    );
    const subdirs = [];
    for (const entry of entries) {
      const name = entry.name;
      if (
        ignoreExcluded &&
        (name === '.git' || name.startsWith('.') || EXCLUDED.has(name))
      )
        continue;
      const fullPath = join(dir, name);
      const entryRel = rel ? `${rel}/${name}` : name;
      const stat = lstatSync(fullPath);
      const kind = stat.isDirectory()
        ? 'd'
        : stat.isFile()
          ? 'f'
          : stat.isSymbolicLink()
            ? 'l'
            : 'o';
      hash.update(
        `${prefix}\0${kind}\0${entryRel}\0${stat.size}\0${stat.mtimeMs}\0${stat.mode}\n`
      );
      if (stat.isDirectory()) {
        subdirs.push({ dir: fullPath, rel: entryRel });
      }
    }
    for (let i = subdirs.length - 1; i >= 0; i--) {
      stack.push(subdirs[i]);
    }
  }
}

function computeInputDigest(root, source) {
  const hash = createHash('sha256');
  const selfPath = fileURLToPath(import.meta.url);
  const selfStat = lstatSync(selfPath);
  hash.update(
    `self\0f\0${selfPath}\0${selfStat.size}\0${selfStat.mtimeMs}\0${selfStat.mode}\n`
  );

  const roots = [
    ['common', join(root, 'skills', 'common')],
    ['source', resolve(source)],
  ];
  const skillsDev = join(root, 'skills-dev');
  if (existsSync(skillsDev)) roots.push(['skills-dev', skillsDev]);
  for (const [idx, pkgRoot] of skillRoots(source).slice(1).entries()) {
    roots.push([`pkg:${idx}`, resolve(pkgRoot)]);
  }

  for (const [label, dir] of roots) {
    if (!existsSync(dir)) continue;
    hash.update(`root\0${label}\0${dir}\n`);
    hashTree(hash, dir, label, { ignoreExcluded: true });
  }
  return hash.digest('hex');
}

function computeTargetDigest(target) {
  const hash = createHash('sha256');
  hashTree(hash, resolve(target), 'target', { ignoreExcluded: false });
  return hash.digest('hex');
}

function readSkillManifest(skillDir, skill) {
  const manifest = join(skillDir, 'package.json');
  const files = existsSync(manifest)
    ? JSON.parse(readFileSync(manifest, 'utf8')).files
    : undefined;
  if (
    files !== undefined &&
    (!Array.isArray(files) ||
      files.some(
        entry =>
          typeof entry !== 'string' ||
          !/^[\w.-]+(?:\/[\w.-]+)*$/.test(entry) ||
          entry.split('/').includes('..')
      ))
  ) {
    throw new Error(
      `Skill package files must list literal relative paths: ${manifest}`
    );
  }
  for (const entry of files ?? []) {
    if (!existsSync(join(skillDir, entry)))
      throw new Error(
        `Missing skill bundle entry: ${skill}/${entry}. Build the skill first.`
      );
  }
  return files;
}

function copySkillTree(srcDir, dstDir, relPrefix, files) {
  let dirCreated = false;
  for (const entry of readdirSync(srcDir, { withFileTypes: true })) {
    const name = entry.name;
    if (name.startsWith('.') || EXCLUDED.has(name) || entry.isSymbolicLink())
      continue;
    const rel = relPrefix ? `${relPrefix}/${name}` : name;
    if (
      files !== undefined &&
      !files.some(
        file =>
          rel === file ||
          rel.startsWith(`${file}/`) ||
          file.startsWith(`${rel}/`)
      )
    )
      continue;
    const srcPath = join(srcDir, name);
    const dstPath = join(dstDir, name);
    if (entry.isDirectory()) {
      copySkillTree(srcPath, dstPath, rel, files);
    } else if (entry.isFile()) {
      if (!dirCreated) {
        mkdirSync(dstDir, { recursive: true });
        dirCreated = true;
      }
      copyFileSync(srcPath, dstPath, constants.COPYFILE_FICLONE);
    }
  }
}

function copyInto(source, target) {
  mkdirSync(target, { recursive: true });
  for (const entry of readdirSync(source, { withFileTypes: true })) {
    const skill = entry.name;
    if (
      skill.startsWith('.') ||
      EXCLUDED.has(skill) ||
      entry.isSymbolicLink() ||
      !entry.isDirectory()
    )
      continue;
    const skillDir = join(source, skill);
    if (!existsSync(join(skillDir, 'SKILL.md'))) continue;
    const files = readSkillManifest(skillDir, skill);
    copySkillTree(skillDir, join(target, skill), '', files);
  }
}
