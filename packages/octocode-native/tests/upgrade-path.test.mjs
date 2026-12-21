import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { test } from 'node:test';
import { join } from 'node:path';
import {
  binPath, fallbackVerdict, fileIdentity, findTarballs, graphResultIds, graphVerdict, isolatedEnv, LAUNCHER_BIN, LAUNCHERS, moduleAncestor,
  packageDir, packStem, parseArgs, parseDaemons, parseFrom, quoteWin, shimTarget, socketFits,
} from '../scripts/upgrade-path-lib.mjs';

const answer = ids => JSON.stringify({ results: [{ index: 0, data: { results: ids.map(id => ({ id })) } }] });

const NAMES = [
  'octocode-mcp-20.2.0.tgz',
  'octocodeai-octocode-native-darwin-arm64-20.2.0.tgz',
  'octocodeai-octocode-native-linux-x64-gnu-20.2.0.tgz',
  'notes.txt',
];

test('parseArgs keeps the CI interface and rejects unknown flags', () => {
  const options = parseArgs(['--packages', 'pkgs', '--from', 'octocode-mcp@19.1.0', '--json', 'out.json']);
  assert.deepEqual(options, {
    packages: 'pkgs', from: { name: 'octocode-mcp', version: '19.1.0', spec: 'octocode-mcp@19.1.0' }, json: 'out.json', keep: false, help: false,
  });
  assert.equal(parseArgs(['--packages', 'p', '--json', 'o']).from, null);
  assert.throws(() => parseArgs(['--packages', 'p']), /--json are required/);
  assert.throws(() => parseArgs(['--packages', 'p', '--json', 'o', '--publish']), /unknown argument '--publish'/);
  assert.throws(() => parseArgs(['--packages', '--json', 'o']), /--packages needs a value/);
});

test('parseFrom keeps the launcher spec as given and rejects other names', () => {
  assert.deepEqual(parseFrom('octocode-mcp@19.1.0'), { name: 'octocode-mcp', version: '19.1.0', spec: 'octocode-mcp@19.1.0' });
  assert.deepEqual(parseFrom(' octocode-mcp@1.0.0-rc.1 '), { name: 'octocode-mcp', version: '1.0.0-rc.1', spec: 'octocode-mcp@1.0.0-rc.1' });
  // The name is never guessed from the version: a spec npm cannot resolve fails at its install.
  assert.equal(parseFrom('octocode-mcp@20.3.2').name, 'octocode-mcp');
  assert.deepEqual(parseFrom('@octocodeai/octocode-mcp@20.3.2'), {
    name: '@octocodeai/octocode-mcp', version: '20.3.2', spec: '@octocodeai/octocode-mcp@20.3.2',
  });
  for (const name of LAUNCHERS) assert.equal(parseFrom(`${name}@1.2.3`).spec, `${name}@1.2.3`);
  assert.throws(() => parseFrom('octocode-mcp'), /must be/);
  assert.throws(() => parseFrom('@octocodeai/octocode-mcp'), /must be/);
  assert.throws(() => parseFrom('octocode-mcp@19.1.0,@octocodeai/octocode-mcp@20.3.2'), /must be/);
  assert.throws(() => parseFrom('octocode-graph@1.0.0'), /must be <@octocodeai\/octocode-mcp\|octocode-mcp>@<version>/);
  assert.throws(() => parseFrom('left-pad@1.0.0'), /must be/);
});

test('findTarballs picks the package and the host platform at one version', () => {
  assert.deepEqual(findTarballs(NAMES, 'darwin-arm64'), {
    version: '20.2.0',
    launcher: 'octocode-mcp',
    mcp: 'octocode-mcp-20.2.0.tgz',
    platform: 'octocodeai-octocode-native-darwin-arm64-20.2.0.tgz',
  });
  assert.equal(findTarballs([...NAMES, 'octocodeai-octocode-native-linux-arm64-gnu-20.2.0.tgz'], 'linux-x64-gnu').platform,
    'octocodeai-octocode-native-linux-x64-gnu-20.2.0.tgz');
  assert.throws(() => findTarballs(NAMES, 'win32-x64-msvc'), /win32-x64-msvc platform tarball, found none/);
  assert.throws(() => findTarballs(['octocode-mcp-20.2.1.tgz', NAMES[1]], 'darwin-arm64'), /versions differ/);
  assert.throws(() => findTarballs([...NAMES, 'octocode-mcp-20.1.0.tgz'], 'darwin-arm64'), /one octocode-mcp tarball, found octocode-mcp-20.2.0.tgz, octocode-mcp-20.1.0.tgz/);
  assert.throws(() => findTarballs(NAMES.slice(1), 'darwin-arm64'), /one octocode-mcp tarball, found none/);
});

test('findTarballs names the launcher package from its pack file name', () => {
  const scoped = ['octocodeai-octocode-mcp-20.3.2.tgz', 'octocodeai-octocode-native-darwin-arm64-20.3.2.tgz'];
  assert.deepEqual(findTarballs(scoped, 'darwin-arm64'), {
    version: '20.3.2',
    launcher: '@octocodeai/octocode-mcp',
    mcp: 'octocodeai-octocode-mcp-20.3.2.tgz',
    platform: 'octocodeai-octocode-native-darwin-arm64-20.3.2.tgz',
  });
  const legacy = findTarballs(['octocode-mcp-19.1.0.tgz', 'octocodeai-octocode-native-darwin-arm64-19.1.0.tgz'], 'darwin-arm64');
  assert.deepEqual([legacy.launcher, legacy.mcp], ['octocode-mcp', 'octocode-mcp-19.1.0.tgz']);
  for (const name of LAUNCHERS) {
    const found = findTarballs([`${packStem(name)}-1.0.0.tgz`, 'octocodeai-octocode-native-linux-x64-gnu-1.0.0.tgz'], 'linux-x64-gnu');
    assert.equal(found.launcher, name);
  }
  assert.throws(() => findTarballs([...scoped, 'octocode-mcp-20.3.2.tgz'], 'darwin-arm64'), /one octocode-mcp tarball, found/);
  assert.throws(() => findTarballs(['xoctocodeai-octocode-mcp-20.3.2.tgz', scoped[1]], 'darwin-arm64'), /found none/);
});

test('packStem is the npm pack file-name stem of a package', () => {
  assert.equal(packStem('@octocodeai/octocode-mcp'), 'octocodeai-octocode-mcp');
  assert.equal(packStem('octocode-mcp'), 'octocode-mcp');
});

test('socketFits holds the warm-server socket to the sockaddr_un limit of the platform', () => {
  const socketLength = dir => join(dir, 'octocode-501', `serve-${'0'.repeat(16)}.sock`).length;
  // The longest temp dir whose socket path still leaves room for its NUL: 103 bytes on macOS, 107 on Linux.
  const longest = limit => `/${'d'.repeat(limit - 1 - socketLength('/') - 1)}`;
  assert.equal(socketLength(longest(104)), 103);
  assert.equal(socketLength(longest(108)), 107);
  assert.equal(socketFits(longest(104), 501, 'darwin'), true);
  assert.equal(socketFits(`${longest(104)}x`, 501, 'darwin'), false);
  assert.equal(socketFits(`${longest(104)}x`, 501, 'linux'), true);
  assert.equal(socketFits(longest(108), 501, 'linux'), true);
  assert.equal(socketFits(`${longest(108)}x`, 501, 'linux'), false);
});

test('shimTarget accepts the bin of the named package only', { skip: process.platform === 'win32' && 'posix symlink shims' }, () => {
  const dir = mkdtempSync(join(tmpdir(), 'upgrade-shim-'));
  try {
    const install = (name, bin) => {
      const pkg = packageDir(dir, name, 'project');
      mkdirSync(join(pkg, 'out'), { recursive: true });
      writeFileSync(join(pkg, 'package.json'), JSON.stringify({ name, bin }));
      writeFileSync(join(pkg, 'out', 'cli'), '#!/usr/bin/env node\n');
      return pkg;
    };
    const scoped = install('@octocodeai/octocode-mcp', 'out/cli');
    const legacy = install('octocode-mcp', { [LAUNCHER_BIN]: 'out/cli' });
    const bin = binPath(dir, LAUNCHER_BIN, 'project');
    mkdirSync(join(dir, 'node_modules', '.bin'), { recursive: true });
    assert.match(shimTarget(bin, scoped, '@octocodeai/octocode-mcp').note, /missing/);
    symlinkSync(join(scoped, 'out', 'cli'), bin);
    assert.equal(shimTarget(bin, scoped, '@octocodeai/octocode-mcp').ok, true);
    // The same command from the other launcher package is not this package's bin.
    assert.equal(shimTarget(bin, legacy, 'octocode-mcp').ok, false);
    rmSync(legacy, { recursive: true });
    assert.match(shimTarget(bin, legacy, 'octocode-mcp').note, /octocode-mcp is not installed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('moduleAncestor finds the nearest node_modules a run under a directory would resolve from', () => {
  const dir = mkdtempSync(join(tmpdir(), 'upgrade-modules-'));
  try {
    const nested = join(dir, 'a', 'b', 'c');
    mkdirSync(nested, { recursive: true });
    mkdirSync(join(dir, 'node_modules'));
    assert.equal(moduleAncestor(nested), dir);
    mkdirSync(join(dir, 'a', 'node_modules'));
    assert.equal(moduleAncestor(nested), join(dir, 'a'));
    assert.equal(moduleAncestor(join(dir, 'a')), join(dir, 'a'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('fileIdentity tells a rewritten file with the same bytes from the same file', () => {
  const dir = mkdtempSync(join(tmpdir(), 'upgrade-file-'));
  try {
    const file = join(dir, 'bin');
    writeFileSync(file, 'same bytes');
    const first = fileIdentity(file);
    assert.equal(fileIdentity(file).ino, first.ino);
    rmSync(file);
    writeFileSync(join(dir, 'other'), 'keeps the old inode in use');
    writeFileSync(file, 'same bytes');
    const second = fileIdentity(file);
    assert.equal(second.sha256, first.sha256);
    assert.equal(second.path, first.path);
    assert.equal(fileIdentity(join(dir, 'missing')), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('isolatedEnv replaces homes, caches, prefix and temp, and drops tokens and Octocode settings', () => {
  const dirs = { home: '/r/home', tmp: '/r/t', npmCache: '/r/cache', globalPrefix: '/r/global' };
  const env = isolatedEnv({
    PATH: '/bin', HOME: '/Users/me', GITHUB_TOKEN: 'real', gh_token: 'real', OCTOCODE_HOME: '/Users/me/.octocode',
    OCTOCODE_ENABLE_LOCAL: '1', npm_config_prefix: '/usr/local', NODE_OPTIONS: '--inspect', TOOLS_TO_RUN: 'x',
  }, dirs, 'linux');
  assert.equal(env.PATH, '/bin');
  assert.equal(env.HOME, '/r/home');
  assert.equal(env.USERPROFILE, '/r/home');
  assert.equal(env.OCTOCODE_HOME, join('/r/home', '.octocode'));
  assert.equal(env.TMPDIR, '/r/t');
  assert.equal(env.npm_config_prefix, '/r/global');
  assert.equal(env.npm_config_cache, '/r/cache');
  for (const name of ['GITHUB_TOKEN', 'gh_token', 'OCTOCODE_ENABLE_LOCAL', 'NODE_OPTIONS', 'TOOLS_TO_RUN']) assert.equal(env[name], undefined, name);
  assert.equal(env.APPDATA, undefined);
  assert.equal(isolatedEnv({}, dirs, 'win32').LOCALAPPDATA, join('/r/home', 'AppData', 'Local'));
});

test('quoteWin leaves plain words alone and quotes cmd.exe metacharacters', () => {
  assert.equal(quoteWin('--version'), '--version');
  assert.equal(quoteWin('C:\\a b\\x.tgz'), '"C:\\a b\\x.tgz"');
  assert.equal(quoteWin('a&b'), '"a&b"');
  assert.equal(quoteWin('say "hi"'), '"say \\"hi\\""');
  assert.equal(quoteWin('C:\\dir with space\\'), '"C:\\dir with space\\\\"');
  assert.equal(quoteWin(''), '""');
});

test('binPath follows npm project and global layouts per platform', () => {
  assert.equal(binPath('/p', 'octocode-mcp', 'project', 'linux'), join('/p', 'node_modules', '.bin', 'octocode-mcp'));
  assert.equal(binPath('/p', 'octocode-mcp', 'project', 'win32'), join('/p', 'node_modules', '.bin', 'octocode-mcp.cmd'));
  assert.equal(binPath('/g', 'octocode-mcp', 'global', 'darwin'), join('/g', 'bin', 'octocode-mcp'));
  assert.equal(binPath('/g', 'octocode-mcp', 'global', 'win32'), join('/g', 'octocode-mcp.cmd'));
});

test('parseDaemons keeps only serve processes whose socket is under the run root', () => {
  const listing = [
    '  101 /x/octocode-mcp serve --socket /run/t/octocode-501/serve-aaaa.sock',
    '  102 /x/octocode-mcp serve --socket /real/T/octocode-501/serve-bbbb.sock',
    '  103 /x/octocode-mcp localSearch --input q.json',
  ].join('\n');
  assert.deepEqual(parseDaemons(listing, '/run/t'), [
    { pid: 101, command: '/x/octocode-mcp serve --socket /run/t/octocode-501/serve-aaaa.sock', socket: '/run/t/octocode-501/serve-aaaa.sock' },
  ]);
});

test('graphVerdict accepts the same answer or a clear rebuild error, never a crash or other data', () => {
  assert.deepEqual(graphResultIds(`noise\n${answer(['b', 'a'])}\n`), ['a', 'b']);
  // 20.3.2 and later answer with `rows`.
  const rows = JSON.stringify({ results: [{ index: 0, data: { target: { id: 't' }, rows: [{ id: 'src/main.ts#main' }] } }] });
  assert.deepEqual(graphResultIds(rows), ['src/main.ts#main']);
  assert.equal(graphVerdict({ status: 0, stdout: rows, stderr: '' }, ['src/main.ts#main']).kind, 'same-data');
  assert.equal(graphResultIds('not json'), null);
  assert.equal(graphVerdict({ status: 0, stdout: answer(['m']), stderr: '' }, ['m']).kind, 'same-data');
  assert.equal(graphVerdict({ status: 0, stdout: answer(['x']), stderr: '' }, ['m']).kind, 'wrong-data');
  assert.equal(graphVerdict({ status: 5, stdout: '', stderr: 'graph format v16 is not supported; rebuild it with graphBuild' }, ['m']).kind, 'clear-error');
  assert.equal(graphVerdict({ status: 5, stdout: '', stderr: 'boom' }, ['m']).kind, 'unclear-error');
  assert.equal(graphVerdict({ status: null, signal: 'SIGSEGV', stdout: '', stderr: '' }, ['m']).kind, 'crash');
  assert.equal(graphVerdict({ status: 139, stdout: '', stderr: 'rebuild' }, ['m']).kind, 'crash');
  assert.equal(graphVerdict({ timedOut: true, status: null }, ['m']).kind, 'timeout');
});

test('fallbackVerdict accepts a fetched binary or a fast error naming the package', () => {
  const name = '@octocodeai/octocode-native-linux-x64-gnu';
  const base = { stdout: '', stderr: '', ms: 5, signal: null };
  assert.equal(fallbackVerdict({ ...base, status: 0, stdout: 'octocode-mcp 1.2.3\n' }, '1.2.3', name).kind, 'fetched');
  assert.equal(fallbackVerdict({ ...base, status: 5, stderr: `platform package '${name}' is not installed. HTTP 404` }, '1.2.3', name).kind, 'clear-error');
  assert.equal(fallbackVerdict({ ...base, status: 5, stderr: 'failed' }, '1.2.3', name).kind, 'unclear');
  assert.equal(fallbackVerdict({ ...base, status: 0, stdout: 'octocode-mcp 1.0.0' }, '1.2.3', name).ok, false);
  assert.equal(fallbackVerdict({ ...base, status: 0, stdout: 'octocode-mcp 1.2.3+01a553b7\n' }, '1.2.3', name).kind, 'fetched');
  assert.equal(fallbackVerdict({ ...base, status: 0, stdout: 'octocode-mcp 1.2.3+nothex' }, '1.2.3', name).ok, false);
  assert.equal(fallbackVerdict({ ...base, timedOut: true, status: null }, '1.2.3', name).kind, 'hang');
});
