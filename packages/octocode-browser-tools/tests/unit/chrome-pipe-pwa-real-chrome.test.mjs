// The Chrome pipe host on a real isolated Chrome: PWA.* reaches Chromium's PWAHandler (the port
// connection answers -32601), through cdp and through the pwa-state flow; cleanup leaves no process.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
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
const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test(
  'PWA methods reach the real PWAHandler through cdp and pwa-state; cleanup ends host and Chrome',
  { skip, timeout: 240000 },
  async () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-pipe-pwa-'));
    const web = spawnPageServer('<!doctype html><title>Pwa</title>');
    const webPort = await new Promise(resolve =>
      web.stdout.once('data', chunk => resolve(Number(chunk)))
    );
    const port = await freePort();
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
    const url = `http://127.0.0.1:${webPort}/`;
    let hostPid, chromePid;
    try {
      assert.equal(cli('open', { port, headless: true, url }).ok, true);
      const recordFile = join(
        cwd,
        '.octocode/octocode-browser-tools/tmp/browser-state',
        `cdp-pipe-host-${port}.json`
      );
      const record = JSON.parse(readFileSync(recordFile, 'utf8'));
      ({ hostPid, chromePid } = record);
      assert.ok(alive(hostPid) && alive(chromePid));
      assert.equal(
        readFileSync(recordFile).length > 0 &&
          (
            await fetch(`http://127.0.0.1:${record.pipePort}/rpc`, {
              method: 'POST',
            })
          ).status,
        401,
        'the host RPC refuses a call without the token'
      );
      const version = await fetch(`http://127.0.0.1:${port}/json/version`);
      assert.equal(
        version.ok,
        true,
        'the port endpoint still serves discovery'
      );

      const viaCdp = cli('cdp', {
        connection: { port },
        method: 'PWA.getOsAppState',
        params: { manifestId: url },
      });
      assert.doesNotMatch(viaCdp.raw, /-32601|not found/i, viaCdp.raw);
      const viaFlow = cli('flow', {
        action: 'run',
        name: 'pwa-state',
        params: { manifestId: url },
        connection: { port },
      });
      assert.doesNotMatch(viaFlow.raw, /-32601|not found/i, viaFlow.raw);
      assert.ok(viaCdp.ok || /-32602|manifest/i.test(viaCdp.raw), viaCdp.raw);
      assert.ok(
        viaFlow.ok || /-32602|manifest/i.test(viaFlow.raw),
        viaFlow.raw
      );

      const refused = cli('flow', {
        action: 'run',
        name: 'pwa-install',
        params: { manifestId: url },
        connection: { port },
      });
      assert.equal(refused.ok, false, 'pwa-install needs acknowledge');
    } finally {
      cli('cleanup', { port });
      web.kill();
      rmSync(cwd, { recursive: true, force: true });
    }
    await new Promise(r => setTimeout(r, 500));
    assert.equal(alive(hostPid), false, 'host process is gone');
    assert.equal(alive(chromePid), false, 'Chrome process is gone');
  }
);
