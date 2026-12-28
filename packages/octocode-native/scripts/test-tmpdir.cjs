'use strict';

/**
 * A private temp root for one Rust test run. rust-tests.cjs (per run) and test-watchdog.cjs
 * (per test binary) create one, pass it to their children as TMPDIR, and remove it when the
 * run ends: pass, fail or kill. A test process that nextest's timeout or the watchdog kills
 * never runs its `TempDir` drop; what it left goes with the root.
 *
 * The implementation is scripts/test-tmp.mjs (shared with every JS test run), with
 * `outsideRepo: true`: the physical root is `<home>/.octocode/tmp/t/rust<n>-<pid>` (matching
 * `crates/test-support/src/tmp_dir.rs`), outside `<repo>/.git` so `IgnoreRules` and `WalkBuilder`
 * canonical ancestor walks never inherit the repo's `.gitignore` or `node_modules`, and never in
 * the OS temp dir. Removing the root stops every process still working in it, then sweeps dead roots.
 */

const path = require('node:path');
const { prepareTemp, removeRoot } = require('../../../scripts/test-tmp.mjs');

const REPO = path.resolve(__dirname, '..', '..', '..');
const NAME = 'rust';
let seq = 0;

/** Creates a root; `remove()` deletes it, and so does the process's exit at the latest. */
function testTmpdir() {
  const { root, exposed, problem } = prepareTemp(REPO, process.cwd(), process.pid, {
    name: `${NAME}${++seq}`,
    outsideRepo: true,
  });
  if (problem) throw new Error(`test temp root: ${problem}`);
  let removed = false;
  const remove = () => {
    if (removed) return;
    removed = true;
    process.removeListener('exit', remove);
    removeRoot(root, exposed);
  };
  process.on('exit', remove);
  return { dir: exposed, root, remove };
}

module.exports = { NAME, REPO, testTmpdir };
