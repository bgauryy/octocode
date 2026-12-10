// Firefox host lifecycle without a real Firefox: a fake executable stands in for it.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const dist = new URL('../../dist/engine/firefox/', import.meta.url);
const { tokenPathMatches } = await import(new URL('host.mjs', dist));
const { firefoxCommandMatches, hostCommandMatches } = await import(
  new URL('registry.mjs', dist)
);
const bin = join(import.meta.dirname, '../../bin/octocode-browser-tools.mjs');
const skip = process.platform === 'win32' && 'needs a POSIX shell';

const alive = pid => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};
const cliIn = cwd => (command, input) => {
  writeFileSync(join(cwd, 'in.json'), JSON.stringify(input));
  const r = spawnSync(
    process.execPath,
    [bin, '/cli', command, '--input', 'in.json', '--json'],
    {
      cwd,
      encoding: 'utf8',
      env: { ...process.env, ...cliIn.env },
    }
  );
  const parsed = JSON.parse(r.stdout || r.stderr);
  return { ...(parsed.structuredContent ?? parsed), raw: r.stdout + r.stderr };
};

test('the relay token check accepts exactly /<token>', () => {
  assert.equal(tokenPathMatches('/abc123', 'abc123'), true);
  for (const bad of [
    undefined,
    '',
    '/abc12',
    '/abc1234',
    'abc123',
    '/ABC123',
    '/abc123?x=1',
  ])
    assert.equal(tokenPathMatches(bad, 'abc123'), false, String(bad));
});

test('host and Firefox command checks need the recorded profile (and the port for Firefox)', () => {
  const session = { profileDir: '/w/state/firefox-profile-9490', port: '9490' };
  assert.equal(
    hostCommandMatches(
      'node /pkg/dist/engine/firefox/host.mjs /w/cfg.json /w/state/firefox-profile-9490',
      session
    ),
    true
  );
  assert.equal(
    hostCommandMatches(
      'node /pkg/other.mjs /w/state/firefox-profile-9490',
      session
    ),
    false
  );
  assert.equal(
    hostCommandMatches(
      'node /pkg/dist/engine/firefox/host.mjs /w/cfg.json /elsewhere',
      session
    ),
    false
  );
  assert.equal(hostCommandMatches('', session), false);
  const ff =
    '/Applications/Firefox.app/Contents/MacOS/firefox --no-remote --profile /w/state/firefox-profile-9490 --remote-debugging-port=9490 about:blank';
  assert.equal(firefoxCommandMatches(ff, session), true);
  assert.equal(
    firefoxCommandMatches(ff.replace('9490 about', '9491 about'), session),
    false
  );
  assert.equal(firefoxCommandMatches('/usr/bin/sleep 300', session), false);
  assert.equal(
    firefoxCommandMatches(
      '/usr/bin/firefox --profile /home/me/real-profile --remote-debugging-port=9490',
      session
    ),
    false
  );
});

test(
  'a failed Firefox start stops the Firefox it spawned before the profile is removed',
  { skip, timeout: 120000 },
  () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-ffhost-'));
    try {
      // Announces a BiDi address nobody serves, so the host fails after Firefox is up.
      const fake = join(cwd, 'firefox');
      const pidFile = join(cwd, 'fake.pid');
      writeFileSync(
        fake,
        `#!/bin/sh\necho $$ > '${pidFile}'\necho 'WebDriver BiDi listening on ws://127.0.0.1:1' >&2\nexec sleep 300\n`
      );
      chmodSync(fake, 0o755);
      const cli = cliIn(cwd);
      cliIn.env = { OCTOCODE_FIREFOX_PATH: fake };
      const opened = cli('open', { browser: 'firefox', port: 9491 });
      assert.equal(opened.ok, false, opened.raw);
      assert.match(opened.error ?? opened.raw, /Firefox did not start/);
      const pid = Number(readFileSync(pidFile, 'utf8'));
      assert.ok(pid > 0);
      assert.equal(alive(pid), false, 'the spawned Firefox was stopped');
    } finally {
      cliIn.env = undefined;
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);

test(
  'cleanup and routing never trust a recorded pid that is another program',
  { skip, timeout: 60000 },
  () => {
    const cwd = mkdtempSync(join(tmpdir(), 'octo-ffpid-'));
    const stranger = spawn('sleep', ['300'], { stdio: 'ignore' });
    try {
      const stateDir = join(
        cwd,
        '.octocode/octocode-browser-tools/tmp/browser-state'
      );
      mkdirSync(stateDir, { recursive: true });
      const profileDir = join(stateDir, 'firefox-profile-9492');
      mkdirSync(profileDir);
      writeFileSync(
        join(stateDir, 'cdp-session-9492.json'),
        JSON.stringify({
          browser: 'firefox',
          pid: stranger.pid,
          firefoxPid: stranger.pid,
          port: '9492',
          profileDir,
          headless: true,
          isolated: true,
          startedAt: 1,
          firefoxPath: 'firefox',
          relayUrl: 'ws://127.0.0.1:1/x',
          sessionId: 's',
        })
      );
      const cli = cliIn(cwd);
      // Routing: the port does not count as a live Firefox, so a Chrome-style tool is not sent to the Firefox engine.
      const targets = cli('tabs', { port: 9492 });
      assert.doesNotMatch(targets.raw, /"browser":"firefox"/);
      // Dry-run /raw open --browser firefox and omitted-port cleanup with --prune-days work cleanly.
      const dryOpen = spawnSync(
        process.execPath,
        [
          bin,
          '/raw',
          'open',
          '--browser',
          'firefox',
          '--port',
          '9492',
          '--dry-run',
        ],
        { cwd, encoding: 'utf8' }
      );
      assert.equal(dryOpen.status, 0, dryOpen.stderr);
      assert.equal(JSON.parse(dryOpen.stdout).executed, false);
      writeFileSync(
        join(stateDir, 'active-session.json'),
        JSON.stringify({
          port: '9492',
          pid: stranger.pid,
          wsUrl: 'ws://127.0.0.1:1/x',
          openedAt: 2,
          reused: false,
        })
      );
      const cleaned = cli('cleanup', { pruneDays: 7 });
      assert.equal(cleaned.ok, true, cleaned.raw);
      assert.equal(cleaned.data.port, '9492');
      assert.ok(cleaned.data.pruned, 'cleanup --prune-days reports pruned');
      assert.equal(
        alive(stranger.pid),
        true,
        'the unrelated process was left alone'
      );
      assert.equal(
        existsSync(profileDir),
        false,
        'the recorded profile is still removed'
      );
    } finally {
      stranger.kill('SIGKILL');
      rmSync(cwd, { recursive: true, force: true });
    }
  }
);
