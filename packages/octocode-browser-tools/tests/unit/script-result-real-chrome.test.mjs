// The `script` tool on real Chrome returns its module's run(cdp) value: the runner saves it in its
// sandboxed run folder, the sandbox hands it to the host's capture folder, and the reply carries it.
import { spawnPageServer } from '../fixtures/page-server.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { freePort } from '../fixtures/free-port.mjs';

const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const chromeCandidates = [
  '/Applications/Google Chrome.app',
  ...process.env.PATH.split(delimiter).flatMap(dir =>
    ['google-chrome', 'chromium', 'chrome'].map(name => join(dir, name))
  ),
];
const skip = !chromeCandidates.some(existsSync) && 'no Chrome installed';

const page =
  '<!doctype html><title>Items</title><ul><li>alpha</li><li>beta</li><li>gamma</li></ul>';

test(
  'script returns run(cdp) value as result; nothing returned keeps the old reply; a value JSON cannot encode fails',
  { skip, timeout: 180000 },
  async () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-script-result-'));
    const web = spawnPageServer(page);
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(Number(chunk)))
    );
    const url = `http://127.0.0.1:${webPort}/`;
    const port = await freePort();
    const cli = (command, input) => {
      writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
      const r = spawnSync(
        process.execPath,
        [bin, '/cli', command, '--input', 'in.json', '--json'],
        { cwd, encoding: 'utf8' }
      );
      const parsed = JSON.parse(r.stdout || r.stderr);
      return parsed.structuredContent ?? parsed;
    };
    const script = (name, body) => {
      writeFileSync(join(cwd, `${name}.mjs`), body);
      return cli('script', {
        file: `${name}.mjs`,
        acknowledge: true,
        connection: { port },
      });
    };
    try {
      assert.equal(cli('open', { port, headless: true, url }).ok, true);

      const counted = script(
        'count',
        `export async function run(cdp) {
  const r = await cdp.send('Runtime.evaluate', { expression: 'document.querySelectorAll("li").length', returnByValue: true });
  return { items: r.result.value };
}\n`
      );
      assert.equal(counted.ok, true, JSON.stringify(counted));
      assert.deepEqual(counted.result, { items: 3 });
      assert.equal(counted.untrustedContent, true);

      const silent = script(
        'silent',
        `export async function run() { console.log('hello'); }\n`
      );
      assert.equal(silent.ok, true, JSON.stringify(silent));
      assert.equal(silent.stdout, 'hello\n');
      assert.equal('result' in silent, false);

      const bigint = script(
        'bigint',
        `export async function run() { return 1n; }\n`
      );
      assert.equal(bigint.ok, false, JSON.stringify(bigint));
      assert.match(bigint.error, /return value/);
      assert.match(bigint.error, /JSON/);
    } finally {
      cli('cleanup', { port });
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
