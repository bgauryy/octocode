// Source: skills/common/scripts/lib/report/scratch.mjs; skill copies are generated.
// Scratch directories for self-tests: <workspace>/.octocode/tmp/<skill-name>/ inside a repository, os.tmpdir() on an installed machine.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { SCRIPT_SKILL_DIR } from './workspace.mjs';

/** OCTOCODE_TEST_TMP_ROOT, else the nearest ancestor of `start` holding .git and skills/; null on an installed copy. */
export function scratchWorkspace(start = path.dirname(fileURLToPath(import.meta.url))) {
  const fromEnv = process.env.OCTOCODE_TEST_TMP_ROOT;
  if (fromEnv && fs.existsSync(fromEnv)) return path.resolve(fromEnv);
  for (let dir = path.resolve(start); ; dir = path.dirname(dir)) {
    if (fs.existsSync(path.join(dir, '.git')) && fs.existsSync(path.join(dir, 'skills'))) return dir;
    if (path.dirname(dir) === dir) return null;
  }
}

/** A fresh `<prefix>XXXXXX` directory, removed by a normal return or throw and by process.exit; returns [dir, cleanup]. */
export function makeScratch(prefix) {
  const workspace = scratchWorkspace();
  let parent = os.tmpdir();
  if (workspace) {
    parent = path.join(workspace, '.octocode', 'tmp', path.basename(SCRIPT_SKILL_DIR));
    fs.mkdirSync(parent, { recursive: true });
  }
  const dir = fs.mkdtempSync(path.join(parent, prefix));
  const cleanup = () => {
    process.off('exit', cleanup);
    fs.rmSync(dir, { recursive: true, force: true });
  };
  process.on('exit', cleanup);
  return [dir, cleanup];
}
