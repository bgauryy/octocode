import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { hermeticEnv } from '../../../test-utils/hermetic-env.ts';
import { checkBinaryVersion, platformRelease, renderFormula } from './brew-formula.mjs';
import { ROOT } from './lib/workspaces.mjs';
import { McpSession } from '../../../packages/octocode-native/scripts/upgrade-path-lib.mjs';
import { resolveNativeBinaryPath } from '../../../packages/octocode-native/bin/resolve-binary.cjs';

test('Homebrew follows the launcher release and rejects a missing or mismatched platform pin', () => {
  const name = '@octocodeai/octocode-native-darwin-arm64';
  const launcher = { version: '20.3.2', optionalDependencies: { [name]: '20.3.2' } };
  assert.equal(platformRelease(launcher, 'darwin-arm64'), name);
  assert.throws(() => platformRelease(launcher, 'darwin-x64'), /darwin-x64/);
  launcher.optionalDependencies[name] = '20.1.0';
  assert.throws(() => platformRelease(launcher, 'darwin-arm64'), /20\.3\.2/);
});

test('the generated formula exercises the standalone CLI and Rust MCP server without Node on PATH', () => {
  const artifact = { url: 'https://registry.example.test/native.tgz', sha256: 'a'.repeat(64) };
  const formula = renderFormula({ macos: { arm: artifact, intel: artifact }, linux: { arm: artifact, intel: artifact } });
  const query = /query = '([^']+)'/.exec(formula)?.[1];
  // Ruby joins the literals that a trailing backslash continues.
  const initialize = /request = ((?:'[^']+'[\s\\]*)+)/.exec(formula)?.[1].replace(/'[\s\\]*'|'\s*$|^'/g, '');
  assert.ok(query && initialize, 'the formula emits CLI and MCP requests');
  assert.match(formula, /^class OctocodeMcp < Formula$/m);
  // `brew style` checks both on the tap.
  assert.match(formula, /^# frozen_string_literal: true\n\n/);
  assert.deepEqual(formula.split('\n').filter(line => line.length > 118 && !line.includes('url "')), []);
  assert.match(formula, /^ {4}bin\.install "octocode-mcp"$/m);
  assert.match(formula, /shell_output\("#\{bin\}\/octocode-mcp --version"\)/);
  const directory = mkdtempSync(path.join(tmpdir(), 'octocode-brew-test-'));
  const env = hermeticEnv(process.env, 'brew-formula');
  const binary = resolveNativeBinaryPath();
  const run = (args, input) => {
    const result = spawnSync(binary, args, {
      cwd: directory, env: { ...env, PATH: directory, OCTOCODE_STORAGE_MODE: 'memory' },
      input, encoding: 'utf8', timeout: 30_000,
    });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    return JSON.parse(result.stdout);
  };
  try {
    writeFileSync(path.join(directory, 'notes.txt'), 'alpha\nneedle beta\n');
    const reply = run(['localFetch', query, '--json']);
    assert.match(reply.results[0].data.content, /2:needle beta/);
    const { result } = run(['mcp'], `${initialize}\n`);
    assert.equal(result.serverInfo.name, 'octocode-mcp');
    assert.ok(result.capabilities.tools);
  } finally {
    rmSync(directory, { recursive: true, force: true });
    rmSync(env.OCTOCODE_HOME, { recursive: true, force: true });
  }
});

test('the npm launcher and the installed native binary serve the same MCP tools and calls', async () => {
  const { resolveInstalledNativeBin } = await import('@octocodeai/octocode-mcp/native');
  const binary = resolveInstalledNativeBin();
  assert.equal(binary, resolveNativeBinaryPath());
  const env = {
    ...hermeticEnv(process.env, 'mcp-distribution'),
    OCTOCODE_TOOLS_PRESET: 'local',
    OCTOCODE_STORAGE_MODE: 'memory',
  };
  const cwd = mkdtempSync(path.join(tmpdir(), 'octocode-mcp-test-'));
  const probe = async (command, args) => {
    const session = new McpSession(command, args, { cwd, env });
    try {
      const init = await session.initialize(30_000);
      assert.ok(init.result, session.stderr);
      const list = await session.request('tools/list', {});
      assert.ok(list.result?.tools.some(tool => tool.name === 'localFetch'), session.stderr);
      const call = await session.request('tools/call', {
        name: 'localFetch', arguments: { queries: [{ path: 'notes.txt' }] },
      });
      assert.ok(call.result && !call.result.isError, session.stderr);
      assert.match(JSON.stringify(call.result.content), /needle beta/);
      return { server: init.result.serverInfo, tools: list.result.tools, content: call.result.content };
    } finally {
      await session.close(1000);
    }
  };
  try {
    writeFileSync(path.join(cwd, 'notes.txt'), 'needle beta\n');
    const npm = await probe(process.execPath, [path.join(ROOT, 'packages/octocode-mcp/out/octocode-mcp')]);
    assert.deepEqual(await probe(binary, ['mcp']), npm);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
    rmSync(env.OCTOCODE_HOME, { recursive: true, force: true });
  }
});

test('checkBinaryVersion accepts the version with a hex fingerprint suffix and rejects anything else', { skip: process.platform === 'win32' }, () => {
  const directory = mkdtempSync(path.join(tmpdir(), 'octocode-brew-version-'));
  const tarballWith = reported => {
    const root = path.join(directory, reported.replace(/\W/g, '_'));
    mkdirSync(path.join(root, 'package'), { recursive: true });
    writeFileSync(path.join(root, 'package', 'octocode-mcp'), `#!/bin/sh\necho "${reported}"\n`, { mode: 0o755 });
    const archive = path.join(root, 'pkg.tgz');
    execFileSync('tar', ['-czf', archive, 'package'], { cwd: root });
    return readFileSync(archive);
  };
  const log = console.log;
  console.log = () => {};
  try {
    checkBinaryVersion(tarballWith('octocode-mcp 1.2.3'), 'linux-x64-gnu', '1.2.3');
    checkBinaryVersion(tarballWith('octocode-mcp 1.2.3+01a553b7'), 'linux-x64-gnu', '1.2.3');
    assert.throws(() => checkBinaryVersion(tarballWith('octocode-mcp 1.3.0+01a553b7'), 'linux-x64-gnu', '1.2.3'), /reports/);
    assert.throws(() => checkBinaryVersion(tarballWith('octocode-mcp 1.2.3+nothex'), 'linux-x64-gnu', '1.2.3'), /reports/);
    assert.throws(() => checkBinaryVersion(tarballWith('octocode 1.2.3'), 'linux-x64-gnu', '1.2.3'), /reports/);
  } finally {
    console.log = log;
    rmSync(directory, { recursive: true, force: true });
  }
});
