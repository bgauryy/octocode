'use strict';

const { readFileSync } = require('fs');
const { spawnSync } = require('child_process');

/**
 * Every published platform package, the one source for them:
 * `scripts/platform-packages.cjs` derives each `npm/<suffix>/` manifest and README
 * and the launchers' `optionalDependencies` from this map.
 */
const PLATFORMS = {
  'darwin-arm64': { triple: 'aarch64-apple-darwin', os: 'darwin', arch: 'arm64', libc: null, label: 'macOS Apple Silicon (arm64)' },
  'darwin-x64': { triple: 'x86_64-apple-darwin', os: 'darwin', arch: 'x64', libc: null, label: 'macOS Intel (x64)' },
  'linux-arm64-gnu': { triple: 'aarch64-unknown-linux-gnu', os: 'linux', arch: 'arm64', libc: 'gnu', label: 'Linux ARM64 (glibc)' },
  'linux-arm64-musl': { triple: 'aarch64-unknown-linux-musl', os: 'linux', arch: 'arm64', libc: 'musl', label: 'Linux ARM64 musl (Alpine Linux)' },
  'linux-x64-gnu': { triple: 'x86_64-unknown-linux-gnu', os: 'linux', arch: 'x64', libc: 'gnu', label: 'Linux x64 (glibc)' },
  'linux-x64-musl': { triple: 'x86_64-unknown-linux-musl', os: 'linux', arch: 'x64', libc: 'musl', label: 'Linux x64 musl (Alpine Linux)' },
  'win32-arm64-msvc': { triple: 'aarch64-pc-windows-msvc', os: 'win32', arch: 'arm64', libc: null, label: 'Windows ARM64 (MSVC)' },
  'win32-x64-msvc': { triple: 'x86_64-pc-windows-msvc', os: 'win32', arch: 'x64', libc: null, label: 'Windows x64 (MSVC)' },
};

/** npm name of the package that carries one platform's binary. */
function platformPackageName(suffix) {
  return `@octocodeai/octocode-native-${suffix}`;
}

/** `true` (musl), `false` (glibc) or `null` when `ldd` is absent or names neither. */
function muslFromLdd(system) {
  try {
    const ldd = system.readLdd?.() ?? readFileSync('/usr/bin/ldd', 'utf8');
    if (ldd.toLowerCase().includes('musl')) return true;
    if (ldd.includes('GNU C Library')) return false;
  } catch {}
  return null;
}

/**
 * Every launch runs this on Linux, so the cheap evidence comes first: glibc's
 * `ldd` script carries its "GNU C Library" header and musl's names musl (the
 * detect-libc rule). The process report (~20 ms) and an `ldd --version` spawn
 * answer only when `ldd` is absent or names neither.
 */
function isMusl(system = {}) {
  const platform = system.platform ?? process.platform;
  if (platform !== 'linux') return false;
  const fromLdd = muslFromLdd(system);
  if (fromLdd !== null) return fromLdd;
  const report = system.report ?? process.report?.getReport?.();
  if (report?.header?.glibcVersionRuntime) return false;
  const probe = system.probe ?? spawnSync('ldd', ['--version'], { encoding: 'utf8' });
  return `${probe.stdout ?? ''}${probe.stderr ?? ''}`
    .toLowerCase()
    .includes('musl');
}

function getPlatformSuffix(system = {}) {
  const platform = system.platform ?? process.platform;
  const arch = system.arch ?? process.arch;
  const libc = platform === 'linux' ? ((system.musl ?? isMusl(system)) ? 'musl' : 'gnu') : null;
  const match = Object.entries(PLATFORMS).find(
    ([, target]) => target.os === platform && target.arch === arch && target.libc === libc
  );
  return match ? match[0] : null;
}

/**
 * The native binary's name: the `octocode-mcp` command, its file in every
 * platform package and the program name its `--version` line starts with.
 */
const NATIVE_BINARY = 'octocode-mcp';

/** File name of the native binary for an OS (`octocode-mcp`, `octocode-mcp.exe`). */
function executableName(os = process.platform) {
  return os === 'win32' ? `${NATIVE_BINARY}.exe` : NATIVE_BINARY;
}

module.exports = { NATIVE_BINARY, PLATFORMS, executableName, getPlatformSuffix, platformPackageName };
