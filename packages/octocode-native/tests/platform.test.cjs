'use strict';
const assert = require('node:assert/strict');
const {
  NATIVE_BINARY,
  PLATFORMS,
  executableName,
  getPlatformSuffix,
} = require('../bin/platform.cjs');
for (const [platform, arch, musl, expected] of [
  ['darwin', 'arm64', false, 'darwin-arm64'],
  ['darwin', 'x64', false, 'darwin-x64'],
  ['win32', 'x64', false, 'win32-x64-msvc'],
  ['win32', 'arm64', false, 'win32-arm64-msvc'],
  ['linux', 'x64', false, 'linux-x64-gnu'],
  ['linux', 'x64', true, 'linux-x64-musl'],
  ['linux', 'arm64', false, 'linux-arm64-gnu'],
  ['linux', 'arm64', true, 'linux-arm64-musl'],
  ['freebsd', 'x64', false, null],
]) {
  assert.equal(getPlatformSuffix({ platform, arch, musl }), expected);
}
assert.ok(Object.hasOwn(PLATFORMS, getPlatformSuffix()));

// The libc answer comes from ldd's text when it names its libc: no process
// report and no `ldd --version` spawn on the per-launch path.
const lddOnly = ldd => ({
  platform: 'linux',
  arch: 'x64',
  readLdd: () => ldd,
  get report() {
    throw new Error('process report read although ldd named its libc');
  },
  get probe() {
    throw new Error('ldd spawned although ldd named its libc');
  },
});
for (const [ldd, expected] of [
  ['#!/bin/bash\n# This file is part of the GNU C Library.\n', 'linux-x64-gnu'],
  ['\x7fELF ... /lib/ld-musl-x86_64.so.1 musl libc', 'linux-x64-musl'],
]) {
  assert.equal(getPlatformSuffix(lddOnly(ldd)), expected);
}
// Neither libc named (or no ldd): the process report decides.
assert.equal(
  getPlatformSuffix({
    platform: 'linux',
    arch: 'x64',
    readLdd: () => '',
    report: { header: { glibcVersionRuntime: '2.39' } },
  }),
  'linux-x64-gnu'
);
// realpath of /usr/bin/ldd naming musl decides before reading report or spawning ldd.
assert.equal(
  getPlatformSuffix({
    platform: 'linux',
    arch: 'x64',
    realpathLdd: () => '/lib/ld-musl-x86_64.so.1',
    get report() {
      throw new Error('process report read although realpath named musl');
    },
    get probe() {
      throw new Error('ldd spawned although realpath named musl');
    },
  }),
  'linux-x64-musl'
);
// sharedObjects naming musl decides without spawning ldd.
assert.equal(
  getPlatformSuffix({
    platform: 'linux',
    arch: 'x64',
    readLdd: () => '',
    report: { header: {}, sharedObjects: ['/lib/ld-musl-x86_64.so.1'] },
    get probe() {
      throw new Error('ldd spawned although sharedObjects named musl');
    },
  }),
  'linux-x64-musl'
);
// Minimal Alpine/distroless without ldd: musl loader path decides without spawning ldd.
assert.equal(
  getPlatformSuffix({
    platform: 'linux',
    arch: 'arm64',
    readLdd: () => {
      throw new Error('ENOENT');
    },
    report: { header: {} },
    exists: p => p === '/lib/ld-musl-aarch64.so.1',
    get probe() {
      throw new Error('ldd spawned although musl loader exists');
    },
  }),
  'linux-arm64-musl'
);
assert.equal(
  getPlatformSuffix({
    platform: 'linux',
    arch: 'arm64',
    readLdd: () => {
      throw new Error('ENOENT');
    },
    report: { header: {} },
    exists: () => false,
    probe: { stdout: '', stderr: 'musl libc (aarch64)' },
  }),
  'linux-arm64-musl'
);
// One binary name for the command, every platform package's file and the
// `--version` line: `octocode-mcp`, with `.exe` on Windows only.
assert.equal(NATIVE_BINARY, 'octocode-mcp');
for (const { os } of Object.values(PLATFORMS)) {
  assert.equal(
    executableName(os),
    os === 'win32' ? 'octocode-mcp.exe' : 'octocode-mcp'
  );
}
assert.equal(
  executableName(),
  process.platform === 'win32' ? 'octocode-mcp.exe' : 'octocode-mcp'
);

// Source checkouts resolve `packages/octocode-native/npm/<suffix>` directly;
// installed `node_modules` copies never consult sibling directories.
{
  const fs = require('node:fs');
  const os = require('node:os');
  const path = require('node:path');
  const {
    PLATFORM_PACKAGE_MISSING,
    resolveNativeBinaryPath,
  } = require('../bin/resolve-binary.cjs');

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'octocode-resolve-bin-'));
  try {
    const suffix = 'darwin-arm64';
    const mcpManifest = path.join(
      tmp,
      'packages',
      'octocode-mcp',
      'package.json'
    );
    const stagedDir = path.join(
      tmp,
      'packages',
      'octocode-native',
      'npm',
      suffix
    );
    const stagedBin = path.join(stagedDir, 'octocode-mcp');
    fs.mkdirSync(path.dirname(mcpManifest), { recursive: true });
    fs.mkdirSync(stagedDir, { recursive: true });
    fs.writeFileSync(mcpManifest, '{"name":"octocode-mcp"}\n');
    fs.writeFileSync(
      path.join(stagedDir, 'package.json'),
      '{"name":"@octocodeai/octocode-native-darwin-arm64"}\n'
    );

    const sourceResolve = spec => {
      if (spec === '../package.json') return mcpManifest;
      throw new Error(`not in node_modules: ${spec}`);
    };
    assert.throws(
      () => resolveNativeBinaryPath({ suffix, resolve: sourceResolve }),
      /binary not found[\s\S]*yarn workspace @octocodeai\/octocode-native build/
    );
    // A directory at the binary path is not a valid executable file.
    fs.mkdirSync(stagedBin);
    assert.throws(
      () => resolveNativeBinaryPath({ suffix, resolve: sourceResolve }),
      /binary not found[\s\S]*yarn workspace @octocodeai\/octocode-native build/
    );
    fs.rmSync(stagedBin, { recursive: true });
    fs.writeFileSync(stagedBin, '#!/bin/sh\n', { mode: 0o755 });
    assert.equal(
      resolveNativeBinaryPath({ suffix, resolve: sourceResolve }),
      stagedBin
    );

    const installedManifest = path.join(
      tmp,
      'node_modules',
      'octocode-mcp',
      'package.json'
    );
    const accidentalSibling = path.join(
      tmp,
      'node_modules',
      'octocode-native',
      'npm',
      suffix
    );
    fs.mkdirSync(path.dirname(installedManifest), { recursive: true });
    fs.mkdirSync(accidentalSibling, { recursive: true });
    fs.writeFileSync(installedManifest, '{"name":"octocode-mcp"}\n');
    fs.writeFileSync(path.join(accidentalSibling, 'package.json'), '{}\n');
    fs.writeFileSync(
      path.join(accidentalSibling, 'octocode-mcp'),
      '#!/bin/sh\n',
      { mode: 0o755 }
    );
    assert.throws(
      () =>
        resolveNativeBinaryPath({
          suffix,
          resolve: spec => {
            if (spec === '../package.json') return installedManifest;
            throw new Error(`missing ${spec}`);
          },
        }),
      err => err.code === PLATFORM_PACKAGE_MISSING && err.suffix === suffix
    );
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

console.log('platform detection ok');
