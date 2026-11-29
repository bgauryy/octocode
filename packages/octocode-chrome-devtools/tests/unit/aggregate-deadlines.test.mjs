import test from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const exec = promisify(execFile);
const packageRoot = resolve(import.meta.dirname, '../..');

test('typed plans and flow runs keep step deadlines without an unrelated aggregate timer', async () => {
  const work = mkdtempSync(join(tmpdir(), 'chrome-plan-deadline-'));
  try {
    await build({
      entryPoints: [join(packageRoot, 'src/invocation.ts')],
      outfile: join(work, 'invocation.mjs'),
      bundle: true,
      platform: 'node',
      format: 'esm',
      target: 'node24',
    });
    mkdirSync(join(work, 'engine'));
    writeFileSync(join(work, 'engine/cli.mjs'), "console.log('{}');\n");
    writeFileSync(
      join(work, 'fixture.mjs'),
      `import {invoke} from './invocation.mjs';
      const timers=[];
      const original=globalThis.setTimeout;
      globalThis.setTimeout=(fn,ms,...args)=>{timers.push(ms);return original(fn,ms,...args)};
      const cases=[
        ['run',{plan:{steps:[{op:'wait',selector:'body',timeoutMs:600000}]}}],
        ['flow',{action:'run',name:'saved-plan'}],
        ['script',{file:'custom.mjs',acknowledge:true}],
        ['flow',{action:'show',name:'saved-plan'}],
      ];
      const rows=[];
      for(const [command,input] of cases){timers.length=0;await invoke(command,input);rows.push({command,action:input.action,timers:[...timers]})}
      console.log(JSON.stringify(rows));`
    );
    const result = await exec(process.execPath, [join(work, 'fixture.mjs')], {
      cwd: work,
      timeout: 10000,
    });
    const rows = JSON.parse(result.stdout);
    assert.deepEqual(
      rows[0].timers,
      [],
      'run is governed by its step deadlines'
    );
    assert.deepEqual(rows[1].timers, [], 'flow run executes a validated plan');
    assert.equal(rows[2].timers.length, 1, 'custom scripts retain their guard');
    assert.equal(rows[3].timers.length, 1, 'flow discovery retains its guard');
    assert.equal(rows[2].timers[0], rows[3].timers[0]);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test('only the installed plan runner avoids the sandbox default aggregate timer', async () => {
  const work = mkdtempSync(join(tmpdir(), 'chrome-sandbox-deadline-'));
  try {
    const engine = join(work, 'engine');
    cpSync(join(packageRoot, 'dist/engine'), engine, { recursive: true });
    await build({
      entryPoints: [join(packageRoot, 'src/engine/cdp-sandbox.mts')],
      outfile: join(engine, 'cdp-sandbox.mjs'),
      bundle: false,
      platform: 'node',
      format: 'esm',
      target: 'node24',
    });
    // Exercise sandbox setup and its timer without needing a listening Chrome.
    writeFileSync(
      join(engine, 'cdp-runner.mjs'),
      "console.log('runner completed');\n"
    );
    const watch = join(work, 'watch.mjs');
    writeFileSync(
      watch,
      `const original=globalThis.setTimeout;globalThis.setTimeout=(fn,ms,...args)=>{console.log('TIMER '+ms);return original(fn,ms,...args)};`
    );
    const custom = join(work, 'browser-execute.mjs');
    writeFileSync(custom, 'export async function run() {}\n');
    const installed = join(engine, 'cdp-checks/browser-execute.mjs');
    const run = async (script, args = []) => {
      const result = await exec(
        process.execPath,
        ['--import', watch, join(engine, 'cdp-sandbox.mjs'), script, ...args],
        { cwd: work, timeout: 10000 }
      );
      assert.match(result.stdout, /runner completed/);
      return [...result.stdout.matchAll(/^TIMER (\d+)$/gm)].map(match =>
        Number(match[1])
      );
    };
    assert.deepEqual(
      await run(installed),
      [],
      'step-bounded plans have no default aggregate timer'
    );
    assert.equal(
      (await run(custom)).length,
      1,
      'a matching basename is still a custom script'
    );
    const explicit = 60000;
    assert.deepEqual(
      await run(installed, ['--script-timeout', String(explicit)]),
      [explicit],
      'an explicit whole-run budget still applies'
    );
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});
