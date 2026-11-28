import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { debugArtifacts, staleArtifacts, stagedNativeArtifacts } from './artifact-freshness.mjs';
import { PLATFORMS, executableName, getPlatformSuffix } from '../../../packages/octocode-native/bin/platform.cjs';
import { DEBUG_BUILD_MARKER } from '../../../packages/octocode-native/scripts/stage-binary.cjs';

const FINGERPRINT = 'aa8c48f2b9d5159056b3e8d61b4d2d6c9b50dd37e725b5f4d524ee33169c5a06';
const VERSION = '20.2.0';

function stage(root, platform, name, body) {
  const dir = path.join(root, platform);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, name), body);
  return path.join(dir, name);
}

test('an artifact that lacks the current contract fingerprint is stale', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-fresh-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const fresh = stage(root, 'darwin-arm64', 'octocode-mcp', `x"fingerprint":"${FINGERPRINT}" ${VERSION}`);
  const old = stage(root, 'linux-arm64-gnu', 'octocode-mcp', `x"fingerprint":"deadbeef" ${VERSION}`);
  assert.deepEqual(staleArtifacts([fresh, old], FINGERPRINT, VERSION), [old]);
});

test('an artifact from another version is stale even with the current fingerprint', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-fresh-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const wrong = stage(root, 'linux-x64-gnu', 'octocode-mcp', `${FINGERPRINT} 20.0.0`);
  assert.deepEqual(staleArtifacts([wrong], FINGERPRINT, VERSION), [wrong]);
});

test('an artifact compiled with debug assertions is a debug build even when it is fresh', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-fresh-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const release = stage(root, 'darwin-arm64', 'octocode-mcp', `${FINGERPRINT} ${VERSION}`);
  const debug = stage(root, 'linux-x64-gnu', 'octocode-mcp', `${FINGERPRINT} ${VERSION} ${DEBUG_BUILD_MARKER}: index out of bounds`);
  assert.deepEqual(staleArtifacts([release, debug], FINGERPRINT, VERSION), []);
  assert.deepEqual(debugArtifacts([release, debug]), [debug]);
});

test('staged native artifacts are the binary of each platform, and nothing else', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-fresh-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const binary = stage(root, 'darwin-arm64', 'octocode-mcp', 'x');
  stage(root, 'darwin-arm64', 'octocode-native.darwin-arm64.node', 'x');
  stage(root, 'darwin-arm64', 'package.json', '{}');
  stage(root, 'win32-x64-msvc', 'octocode-mcp.exe', 'x');
  // Another name, or the other OS's file name, is not the platform's binary.
  stage(root, 'linux-x64-gnu', 'octocode', 'x');
  stage(root, 'linux-x64-gnu', 'octocode-mcp.exe', 'x');
  stage(root, 'not-a-platform', 'octocode-mcp', 'x');
  assert.deepEqual(stagedNativeArtifacts(root, { all: true }).sort(), [binary, path.join(root, 'win32-x64-msvc', 'octocode-mcp.exe')].sort());
});

test('local freshness ignores stale foreign binaries while explicit all-platform checks retain them', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-fresh-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const host = getPlatformSuffix();
  const foreign = Object.keys(PLATFORMS).find(platform => platform !== host);
  const fresh = stage(root, host, executableName(PLATFORMS[host].os), `${FINGERPRINT} ${VERSION}`);
  const stale = stage(root, foreign, executableName(PLATFORMS[foreign].os), 'old');
  assert.deepEqual(stagedNativeArtifacts(root), [fresh]);
  assert.deepEqual(staleArtifacts(stagedNativeArtifacts(root), FINGERPRINT, VERSION), []);
  assert.deepEqual(staleArtifacts(stagedNativeArtifacts(root, { all: true }), FINGERPRINT, VERSION), [stale]);
});
