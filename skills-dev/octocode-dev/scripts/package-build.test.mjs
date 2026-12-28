import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { bundleDocs, publishOutputs, REPO_BLOB_URL, stagePackage } from './package-build.mjs';

const files = dir => readdirSync(dir, { withFileTypes: true, recursive: true })
  .filter(entry => entry.isFile())
  .map(entry => relative(dir, join(entry.parentPath, entry.name)))
  .sort();

// A synthetic repository, so staging never writes into the shared tree.
function repo() {
  const root = mkdtempSync(join(tmpdir(), 'package-stage-'));
  mkdirSync(join(root, 'skills', 'alpha', 'references'), { recursive: true });
  writeFileSync(join(root, 'skills', 'alpha', 'SKILL.md'), 'alpha skill');
  writeFileSync(join(root, 'skills', 'alpha', 'references', 'guide.md'), 'guide');
  mkdirSync(join(root, 'docs', 'guides'), { recursive: true });
  writeFileSync(join(root, 'docs', 'README.md'), '[tools](guides/TOOLS.md) and [package](../packages/x/README.md#setup)');
  writeFileSync(join(root, 'docs', 'guides', 'TOOLS.md'), 'tools');
  const pkg = join(root, 'packages', 'p');
  mkdirSync(join(pkg, 'skills', 'removed'), { recursive: true });
  writeFileSync(join(pkg, 'skills', 'removed', 'SKILL.md'), 'stale skill');
  mkdirSync(join(pkg, 'dist', 'docs'), { recursive: true });
  writeFileSync(join(pkg, 'dist', 'docs', 'OLD.md'), 'stale doc');
  return { root, pkg };
}

test('stagePackage ships every repo skill and doc into the package and drops stale copies', () => {
  const { root, pkg } = repo();
  try {
    const staged = stagePackage(pkg, 'dist', root);
    assert.deepEqual(staged, { skills: join(pkg, 'skills'), docs: join(pkg, 'dist', 'docs') });
    assert.deepEqual(files(staged.skills), files(join(root, 'skills')));
    assert.equal(readFileSync(join(staged.skills, 'alpha', 'SKILL.md'), 'utf8'), 'alpha skill');
    assert.equal(existsSync(join(staged.skills, 'removed')), false, 'a skill gone from the repo leaves the package');
    assert.deepEqual(files(staged.docs), files(join(root, 'docs')));
    assert.equal(existsSync(join(staged.docs, 'OLD.md')), false, 'a doc gone from the repo leaves the package');
    const readme = readFileSync(join(staged.docs, 'README.md'), 'utf8');
    assert.ok(readme.includes('](guides/TOOLS.md)'), 'a link inside docs/ stays relative');
    assert.ok(readme.includes(`](${REPO_BLOB_URL}packages/x/README.md#setup)`), 'a link leaving docs/ points at the repository');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('stagePackage refuses a repository without docs instead of shipping none', () => {
  const { root, pkg } = repo();
  try {
    rmSync(join(root, 'docs'), { recursive: true, force: true });
    assert.throws(() => stagePackage(pkg, 'dist', root), /documentation directory is missing/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('bundleDocs warm stamp skips rewriting untouched outputs and invalidates on source or target changes', () => {
  const { root, pkg } = repo();
  const stampDir = join(root, 'stamps');
  try {
    const out = bundleDocs(pkg, 'dist', root, { stampDir });
    const readmeOut = join(out, 'README.md');
    const toolsOut = join(out, 'guides', 'TOOLS.md');
    assert.equal(existsSync(join(out, 'OLD.md')), false);
    assert.equal(existsSync(join(root, '.octocode')), false, 'synthetic repo leaves no .octocode folder');

    const before = statSync(readmeOut);
    assert.equal(bundleDocs(pkg, 'dist', root, { stampDir }), out);
    const after = statSync(readmeOut);
    assert.equal(after.ino, before.ino, 'warm hit keeps existing output file without recreating it');
    assert.equal(after.mtimeMs, before.mtimeMs, 'warm hit does not rewrite untouched output file');

    // Source doc edit invalidates stamp.
    writeFileSync(join(root, 'docs', 'guides', 'TOOLS.md'), 'updated tools doc');
    bundleDocs(pkg, 'dist', root, { stampDir });
    assert.equal(readFileSync(toolsOut, 'utf8'), 'updated tools doc');

    // Target doc modification invalidates stamp.
    writeFileSync(toolsOut, 'tampered');
    bundleDocs(pkg, 'dist', root, { stampDir });
    assert.equal(readFileSync(toolsOut, 'utf8'), 'updated tools doc');

    // Target doc deletion invalidates stamp.
    rmSync(toolsOut);
    bundleDocs(pkg, 'dist', root, { stampDir });
    assert.equal(readFileSync(toolsOut, 'utf8'), 'updated tools doc');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('the published package stages skills and docs when packed', () => {
  const root = join(import.meta.dirname, '..', '..', '..');
  const read = path => JSON.parse(readFileSync(join(root, path), 'utf8'));
  const mcp = read('packages/octocode-mcp/package.json');
  assert.ok(mcp.files.includes('skills/**'), 'octocode-mcp files list the staged skills');
  assert.ok(mcp.files.includes('dist/docs/**'), 'octocode-mcp files list the staged docs');
  assert.match(mcp.scripts.prepack, /package-build\.mjs stage dist\b/);
});

// The graph package and the launcher's users load dist/ while a build runs: every output is prepared while the
// old files still stand, and each new file replaces its old one whole.
const published = t => {
  const root = mkdtempSync(join(tmpdir(), 'publish-outputs-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = join(root, 'dist');
  mkdirSync(dir);
  writeFileSync(join(dir, 'native.js'), 'old');
  writeFileSync(join(dir, 'gone.js'), 'stale');
  return { root, dir, read: name => readFileSync(join(dir, name), 'utf8') };
};

test('publishOutputs keeps every old file until all outputs are ready, then holds exactly the outputs', t => {
  const { root, dir, read } = published(t);
  const seen = [];
  const output = (name, contents, mode) => ({
    path: join(dir, name),
    mode,
    get contents() {
      seen.push(read('native.js'), read('gone.js'));
      return contents;
    },
  });
  publishOutputs(dir, [output('native.js', 'new'), output('index.js', 'bin', 0o755)]);
  assert.deepEqual([...new Set(seen)], ['old', 'stale']);
  assert.deepEqual(readdirSync(dir).toSorted(), ['index.js', 'native.js']);
  assert.equal(read('native.js'), 'new');
  if (process.platform !== 'win32') assert.equal(statSync(join(dir, 'index.js')).mode & 0o777, 0o755);
  assert.deepEqual(readdirSync(root), ['dist'], 'no staging folder is left');
});

test('publishOutputs leaves the old files when an output cannot be prepared', t => {
  const { root, dir, read } = published(t);
  const broken = { path: join(dir, 'native.js'), get contents() { throw new Error('bundle failed'); } };
  assert.throws(() => publishOutputs(dir, [broken]), /bundle failed/);
  assert.equal(read('native.js'), 'old');
  assert.deepEqual(readdirSync(root), ['dist']);
});

test('publishOutputs refuses an output outside its folder before it changes a file', t => {
  const { root, dir, read } = published(t);
  const output = path => ({ path, contents: 'new' });
  assert.throws(() => publishOutputs(dir, [output(join(dir, 'native.js')), output(join(root, 'elsewhere.js'))]), /outside/);
  assert.equal(read('native.js'), 'old');
  assert.deepEqual(readdirSync(root), ['dist']);
});

test('a failed config compile leaves the previous runtime and schema available', async () => {
  const { buildConfig } = await import('../../../packages/octocode-config/build.mjs');
  const { root, pkg } = repo();
  try {
    const entry = join(pkg, 'dist', 'index.js');
    const schema = join(pkg, 'dist', 'contracts', 'schema.js');
    mkdirSync(join(pkg, 'dist', 'contracts'));
    mkdirSync(join(pkg, 'src'));
    writeFileSync(entry, 'previous runtime');
    writeFileSync(schema, 'previous schema');
    writeFileSync(join(pkg, 'src', 'index.ts'), 'export const value = 1;');
    writeFileSync(join(pkg, 'tsconfig.build.json'), '{ "compilerOptions": { "invalidFlag": true } }');
    await assert.rejects(buildConfig(pkg), /invalidFlag/);
    assert.equal(readFileSync(entry, 'utf8'), 'previous runtime');
    assert.equal(readFileSync(schema, 'utf8'), 'previous schema');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
