import {
  constants,
  copyFileSync,
  cpSync,
  existsSync,
  lstatSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { buildSync } from 'esbuild';
import { basename, join, relative, resolve, sep } from 'node:path';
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
  const { reportDirs } = buildCommon({ root: resolve(source, '..') });
  rmSync(target, { recursive: true, force: true });
  copyInto(source, target);
  compactReports(
    reportDirs
      .filter(dir => resolve(dir, '..') === resolve(source))
      .map(dir => resolve(target, basename(dir), 'scripts/lib/report'))
      .filter(existsSync)
  );
  for (const base of skillRoots(source).slice(1)) copyInto(base, target);
}

// All managed copies share one source. Compile once, keeping relative imports
// for the CLI, its self-test and the RFC tracer. Only touch staged files.
function compactReports(dirs) {
  if (!dirs.length) return;
  const { outputFiles, metafile } = buildSync({
    absWorkingDir: dirs[0],
    entryPoints: [
      'render.mjs',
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

function copyInto(source, target) {
  const manifests = new Map();
  cpSync(source, target, {
    recursive: true,
    filter: path => {
      const name = basename(path);
      if (
        name.startsWith('.') ||
        EXCLUDED.has(name) ||
        lstatSync(path).isSymbolicLink()
      )
        return false;
      const rel = relative(source, path);
      const [skill, ...parts] = rel ? rel.split(sep) : [];
      if (
        skill &&
        !parts.length &&
        (!lstatSync(path).isDirectory() || !existsSync(join(path, 'SKILL.md')))
      )
        return false;
      if (!skill || !parts.length) return true;
      if (!manifests.has(skill)) {
        const manifest = join(source, skill, 'package.json');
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
          if (!existsSync(join(source, skill, entry)))
            throw new Error(
              `Missing skill bundle entry: ${skill}/${entry}. Build the skill first.`
            );
        }
        manifests.set(skill, files);
      }
      const files = manifests.get(skill);
      const entry = parts.join('/');
      return (
        files === undefined ||
        files.some(
          file =>
            entry === file ||
            entry.startsWith(`${file}/`) ||
            file.startsWith(`${entry}/`)
        )
      );
    },
  });
}
