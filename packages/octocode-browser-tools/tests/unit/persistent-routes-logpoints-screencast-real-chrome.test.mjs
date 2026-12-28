// State the Chrome pipe host keeps between separate tool calls, on a real isolated Chrome:
// logpoints (non-pausing, survive reload), blocked URLs and screencast recordings.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';
import { spawnPageServer } from '../fixtures/page-server.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

// Line 3 (0-based) is the body of work().
const PAGE = [
  '<!doctype html><title>Persist</title>',
  '<script>',
  'function work(n) {',
  '  return n + 1;',
  '}',
  '</script>',
].join('\n');

const withBrowser = async body => {
  const cwd = mkdtempSync(join(tmpdir(), 'octo-persist-'));
  const web = spawnPageServer(PAGE);
  const webPort = await new Promise(resolve =>
    web.stdout.once('data', chunk => resolve(Number(chunk)))
  );
  const port = await freePort();
  const url = `http://127.0.0.1:${webPort}/`;
  const cli = (command, input) => {
    writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
    const r = spawnSync(
      process.execPath,
      [bin, '/cli', command, '--input', 'in.json', '--json'],
      { cwd, encoding: 'utf8' }
    );
    const parsed = JSON.parse(r.stdout || r.stderr);
    return {
      ...(parsed.structuredContent ?? parsed),
      raw: r.stdout + r.stderr,
    };
  };
  const run = steps => cli('run', { connection: { port }, plan: { steps } });
  const flow = (name, params) =>
    cli('flow', { action: 'run', name, params, connection: { port } });
  const stepData = result => result.flow.steps.at(-1).data;
  try {
    assert.equal(cli('open', { port, headless: true, url }).ok, true);
    await body({ cli, run, flow, stepData, url, cwd, port });
  } finally {
    cli('cleanup', { port });
    web.kill();
    rmSync(cwd, { recursive: true, force: true });
  }
};

test(
  'a logpoint set in one run logs without pausing after a reload in another run, until cleared',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ run, flow, stepData, cwd }) => {
      const set = flow('logpoint-set', {
        urlRegex: '127\\.0\\.0\\.1',
        lineNumber: 3,
        expression: 'n * 10',
      });
      assert.equal(set.ok, true, set.raw);
      const { breakpointId } = stepData(set);
      const logFile = join(cwd, stepData(set).logFile);
      assert.ok(breakpointId);

      const reloaded = run([{ op: 'reload' }]);
      assert.equal(reloaded.ok, true, reloaded.raw);
      const called = run([{ op: 'evaluate', expression: 'work(41)' }]);
      assert.equal(called.ok, true, called.raw);
      assert.equal(stepData(called).result, 42, 'execution did not pause');
      await new Promise(r => setTimeout(r, 500));
      const logged = readFileSync(logFile, 'utf8')
        .trim()
        .split('\n')
        .map(line => JSON.parse(line));
      assert.deepEqual(logged.at(-1).values, [410]);

      const cleared = flow('logpoint-clear', { breakpointId });
      assert.equal(cleared.ok, true, cleared.raw);
      assert.equal(
        stepData(run([{ op: 'evaluate', expression: 'work(7)' }])).result,
        8
      );
      await new Promise(r => setTimeout(r, 500));
      assert.doesNotMatch(readFileSync(logFile, 'utf8'), /\[70\]/);
    })
);

test(
  'block-urls-persist blocks matching requests across separate runs until cleared',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ run, flow, stepData, url }) => {
      const probe = `fetch(${JSON.stringify(`${url}probe`)}).then(r => r.status, () => 'blocked')`;
      const status = () =>
        stepData(run([{ op: 'evaluate', expression: probe }])).result;
      assert.equal(status(), 200);
      const blocked = flow('block-urls-persist', {
        url: `${url}probe*`,
        acknowledge: true,
      });
      assert.equal(blocked.ok, true, blocked.raw);
      assert.equal(status(), 'blocked');
      assert.equal(status(), 'blocked', 'still blocked in a later run');
      const cleared = flow('block-urls-persist', { acknowledge: true });
      assert.equal(cleared.ok, true, cleared.raw);
      assert.equal(status(), 200);
    })
);

test(
  'a screencast started in one run records a later run and stop writes frames, manifest and player',
  { skip, timeout: 240000 },
  () =>
    withBrowser(async ({ run, flow, stepData, cwd }) => {
      const started = flow('screencast-start', { maxFrames: 20 });
      assert.equal(started.ok, true, started.raw);
      const busy = run([
        {
          op: 'evaluate',
          expression:
            "document.body.style.background = 'red'; new Promise(r => setTimeout(() => { document.body.style.background = 'blue'; r(1); }, 400))",
        },
        { op: 'wait', ms: 400 },
      ]);
      assert.equal(busy.ok, true, busy.raw);
      const stopped = flow('screencast-stop', {});
      assert.equal(stopped.ok, true, stopped.raw);
      const { frameCount } = stepData(stopped);
      const at = file => join(cwd, file);
      const dir = at(stepData(stopped).dir);
      const manifestFile = at(stepData(stopped).manifestFile);
      const playerHtml = at(stepData(stopped).playerHtml);
      assert.ok(frameCount > 0 && frameCount <= 20, `frames ${frameCount}`);
      const base = join(cwd, '.octocode/octocode-browser-tools/tmp');
      assert.ok(
        dir.startsWith(join(cwd, '.octocode/octocode-browser-tools/tmp')) ||
          dir.includes('octocode-browser-tools/tmp/screencasts')
      );
      const manifest = JSON.parse(readFileSync(manifestFile, 'utf8'));
      assert.equal(manifest.frameCount, frameCount);
      assert.ok(existsSync(playerHtml));
      assert.equal(
        readdirSync(dir).filter(f => f.startsWith('frame-')).length,
        frameCount
      );
      assert.equal(statSync(manifestFile).mode & 0o777, 0o600);
      assert.deepEqual(readdirSync(join(cwd, '.octocode')), [
        'octocode-browser-tools',
      ]);
      assert.ok(existsSync(base));
    })
);
