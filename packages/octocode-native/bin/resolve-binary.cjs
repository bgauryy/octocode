'use strict';

/**
 * Shared platform → binary resolver: the single place that maps the current
 * platform to its compiled native binary. The `octocode-mcp` launcher (and
 * `octocode-graph`, through its `./native` export) bundles it and spawns the
 * binary directly.
 */

const { dirname, join, resolve } = require('path');
const { existsSync, statSync } = require('fs');
const {
  PLATFORMS,
  executableName,
  getPlatformSuffix,
  platformPackageName,
} = require('./platform.cjs');

/** `error.code` when this platform's package was not installed (a skipped optional dependency). */
const PLATFORM_PACKAGE_MISSING = 'OCTOCODE_PLATFORM_PACKAGE_MISSING';

function packageDir(name, resolveManifest = require.resolve) {
  // require.resolve finds the package.json; strip it to get the dir.
  return resolveManifest(`${name}/package.json`).replace(
    /[\/\\]package\.json$/,
    ''
  );
}

/**
 * In the monorepo source checkout (outside any `node_modules` tree), `build:dev`
 * stages the host binary into `packages/octocode-native/npm/<suffix>`.
 */
function sourcePlatformDir(suffix, resolveManifest = require.resolve) {
  try {
    const selfManifest = resolveManifest('../package.json');
    if (/(^|[\\/])node_modules[\\/]/.test(selfManifest)) return null;
    const candidate = resolve(
      dirname(selfManifest),
      '..',
      'octocode-native',
      'npm',
      suffix
    );
    return existsSync(join(candidate, 'package.json')) ? candidate : null;
  } catch {
    return null;
  }
}

/** Platform packages installed for other platforms: node_modules copied from another machine. */
function foreignPlatformPackages(suffix, resolveManifest = require.resolve) {
  return Object.keys(PLATFORMS).filter(other => {
    if (other === suffix) return false;
    try {
      packageDir(platformPackageName(other), resolveManifest);
      return true;
    } catch {
      return false;
    }
  });
}

function missingPackageError(suffix, resolveManifest = require.resolve) {
  const name = platformPackageName(suffix);
  const foreign = foreignPlatformPackages(suffix, resolveManifest);
  const reason = foreign.length
    ? `node_modules holds ${foreign.join(', ')} instead: it was installed on another platform ` +
      '(copied into a container, VM or another machine). Reinstall dependencies on this machine.'
    : 'The optional dependency was skipped (--omit=optional, --no-optional, or a lockfile written ' +
      'on another platform). Reinstall with optional dependencies enabled.';
  return Object.assign(
    new Error(
      `octocode: platform package '${name}' is not installed.\n${reason}`
    ),
    {
      code: PLATFORM_PACKAGE_MISSING,
      suffix,
    }
  );
}

/**
 * Resolve the absolute path to the native binary for the current platform.
 * Throws a descriptive Error when the platform is unsupported, the platform
 * package was not installed (`code: PLATFORM_PACKAGE_MISSING`), or the binary
 * is absent.
 *
 * @returns {string} absolute path to the native binary
 */
function resolveNativeBinaryPath(options = {}) {
  const resolveManifest = options.resolve ?? require.resolve;
  const suffix =
    options.suffix !== undefined ? options.suffix : getPlatformSuffix();
  if (!suffix) {
    const key = `${process.platform}-${process.arch}`;
    throw new Error(
      `octocode: unsupported platform '${key}'.\n` +
        `Supported: ${Object.keys(PLATFORMS).join(', ')}`
    );
  }

  let dir = sourcePlatformDir(suffix, resolveManifest);
  if (!dir) {
    try {
      dir = packageDir(platformPackageName(suffix), resolveManifest);
    } catch {
      throw missingPackageError(suffix, resolveManifest);
    }
  }

  const binaryPath = join(dir, executableName(PLATFORMS[suffix]?.os));
  if (!statSync(binaryPath, { throwIfNoEntry: false })?.isFile()) {
    throw new Error(
      `octocode: binary not found at '${binaryPath}'.\n` +
        'Rebuild: yarn workspace @octocodeai/octocode-native build'
    );
  }
  return binaryPath;
}

module.exports = { PLATFORM_PACKAGE_MISSING, resolveNativeBinaryPath };
