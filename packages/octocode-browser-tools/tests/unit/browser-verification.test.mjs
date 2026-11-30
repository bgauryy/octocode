import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  checkInventory,
  readSummaryLine,
  requireProof,
  selectCases,
} from '../../tools/verify-browser.mjs';

const exec = promisify(execFile);
const root = resolve(import.meta.dirname, '../..');

for (const option of [
  '--test-name-pattern=selected',
  '--test-skip-pattern=required',
  '--test-only',
  '--test-shard=2/2',
])
  test(`inherited ${option} cannot turn a filtered child run into browser proof`, async () => {
    const work = mkdtempSync(join(tmpdir(), 'browser-filter-'));
    try {
      const passing = join(work, 'selected.mjs');
      const failing = join(work, 'required.mjs');
      writeFileSync(
        passing,
        "import test from 'node:test'; test.only('selected',()=>{});\n"
      );
      writeFileSync(
        failing,
        "import test from 'node:test'; test('required',()=>{throw Error('required scenario failed')});\n"
      );
      const harness = `
        import {spawnSync} from 'node:child_process';
        import {readSummaryLine,requireProof} from ${JSON.stringify(pathToFileURL(join(root, 'tools/verify-browser.mjs')).href)};
        const child = spawnSync(process.execPath, ['--test','--test-reporter=tap',${JSON.stringify(passing)},${JSON.stringify(failing)}], {encoding:'utf8'});
        const summary = {};
        for (const line of child.stdout.split(/\\r?\\n/)) readSummaryLine(summary,line);
        console.log(JSON.stringify({status:child.status,summary}));
        requireProof(summary,child.status);
      `;
      const env = { ...process.env, NODE_OPTIONS: option };
      delete env.NODE_TEST_CONTEXT;
      await assert.rejects(
        exec(process.execPath, ['--input-type=module', '-e', harness], { env }),
        error => {
          assert.match(error.stderr, /NODE_OPTIONS.*unset/);
          return true;
        }
      );
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
  });

test('browser proof inventory selects actual existing tests and rejects unknown scenarios', () => {
  const all = checkInventory();
  assert.ok(all.length > 0);
  assert.equal(new Set(all).size, all.length);
  const selected = selectCases(['frames', 'input']);
  assert.deepEqual(
    selected.map(row => row.id),
    ['frames', 'input']
  );
  assert.ok(checkInventory(selected).every(file => all.includes(file)));
  assert.throws(() => selectCases(['typo']), /Unknown browser scenario/);
});

test('--check validates every scenario without opening a browser or binding a socket', async () => {
  const result = await exec(
    process.execPath,
    ['tools/verify-browser.mjs', '--check'],
    { cwd: root }
  );
  const report = JSON.parse(result.stdout);
  assert.equal(report.mode, '--check');
  assert.deepEqual(report.files, checkInventory());
  assert.doesNotMatch(result.stdout, /Chrome handshake/);
});

for (const kind of ['pass', 'skip', 'todo', 'fail'])
  test(`release proof interprets an actual node:test ${kind} result honestly`, async () => {
    const work = mkdtempSync(join(tmpdir(), 'browser-proof-'));
    try {
      const file = join(work, 'fixture.mjs');
      const options =
        kind === 'skip'
          ? '{skip:"fixture browser unavailable"}'
          : kind === 'todo'
            ? '{todo:true}'
            : '{}';
      writeFileSync(
        file,
        `import test from 'node:test'; test('fixture',${options},()=>{${kind === 'fail' ? 'throw new Error("fixture failure")' : ''}});`
      );
      let status = 0;
      // Start a separate test runner, not a child in this test runner's serialized protocol.
      const env = { ...process.env };
      delete env.NODE_TEST_CONTEXT;
      delete env.NODE_OPTIONS;
      const out = await exec(
        process.execPath,
        ['--test', '--test-reporter=tap', file],
        { env }
      ).catch(error => {
        status = error.code;
        return error;
      });
      const summary = {};
      for (const line of out.stdout.split(/\r?\n/))
        readSummaryLine(summary, line);
      if (kind === 'pass')
        assert.doesNotThrow(() => requireProof(summary, status, env));
      else
        assert.throws(
          () => requireProof(summary, status, env),
          /proof incomplete/
        );
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
  });

test('absent summaries and terminated runners cannot become successful proof', () => {
  assert.throws(() => requireProof({}, 0, {}), /proof incomplete/);
  assert.throws(
    () =>
      requireProof(
        { tests: 1, pass: 1, fail: 0, cancelled: 0, skipped: 0, todo: 0 },
        null,
        {}
      ),
    /proof incomplete/
  );
});

for (const [name, value] of [
  ['NODE_OPTIONS', '--test-name-pattern=selected'],
  ['NODE_OPTIONS', '--max-old-space-size=256'],
  ['NODE_TEST_CONTEXT', 'child-v8'],
])
  test(`--run rejects inherited ${name}=${value} before browser preflight`, async () => {
    const env = { ...process.env };
    delete env.NODE_OPTIONS;
    delete env.NODE_TEST_CONTEXT;
    env[name] = value;
    await assert.rejects(
      exec(process.execPath, ['tools/verify-browser.mjs', '--run'], {
        cwd: root,
        env,
      }),
      error => {
        assert.match(error.stderr, new RegExp(`${name}.*unset`));
        assert.doesNotMatch(error.stdout, /Chrome handshake/);
        return true;
      }
    );
  });
