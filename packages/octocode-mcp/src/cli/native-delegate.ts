// The npm CLI only starts the native binary. The platform resolver and the
// signal-forwarding launcher are the native package's own scripts, bundled
// here at build time; the binary comes from the one per-platform package npm
// installs (`optionalDependencies`, selected by its `os`/`cpu`/`libc`). When npm
// skipped that package, a bundled launcher downloads it once, at the exact
// pinned version, into the Octocode home.
//
// Every call pays this module's startup, so the common path evaluates only the
// resolver and the launcher. The registry fallback (crypto, zlib, tar) and
// `@octocodeai/config` (its settings table) load on first use: the fallback
// when the platform package is missing, config when `OCTOCODE_NATIVE_BIN` is set.
import { statSync } from 'node:fs';
import * as resolver from '../../../octocode-native/bin/resolve-binary.cjs';
import { servesMcp } from '../serves-mcp.js';

/** Total fallback download timeout budget when launched as an MCP server (<60s client timeout). */
export const MCP_FETCH_TIMEOUT_MS = 45_000;

export interface ResolveNativeOptions {
  argv?: readonly string[];
  timeoutMs?: number;
}

declare const __OCTOCODE_BUNDLED__: boolean | undefined;
declare const __OCTOCODE_NATIVE_VERSION__: string | undefined;
const devOverrideOptions = {
  bundled:
    typeof __OCTOCODE_BUNDLED__ !== 'undefined' &&
    __OCTOCODE_BUNDLED__ === true,
};
/** The pinned platform package version; only a bundled launcher has one. */
export const bundledNativeVersion =
  typeof __OCTOCODE_NATIVE_VERSION__ === 'string'
    ? __OCTOCODE_NATIVE_VERSION__
    : undefined;

type NativeBin = { bin: string } | { error: string };

export class NativeLaunchError extends Error {
  override name = 'NativeLaunchError';
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function missingSuffix(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) return undefined;
  if (!('code' in error) || !('suffix' in error)) return undefined;
  return error.code === resolver.PLATFORM_PACKAGE_MISSING &&
    typeof error.suffix === 'string'
    ? error.suffix
    : undefined;
}

/**
 * `OCTOCODE_NATIVE_BIN` when the shared development-override rule honours it.
 * An ignored override is said on stderr (stdout carries the CLI result or the
 * MCP stream), so a caller testing a candidate binary knows it is not running.
 */
async function devOverride(
  requested: string,
  env: NodeJS.ProcessEnv
): Promise<string | undefined> {
  const { devOverridesAllowed } = await import('./native-config.js');
  if (devOverridesAllowed(env, devOverrideOptions)) return requested;
  process.stderr.write(
    `octocode: OCTOCODE_NATIVE_BIN is ignored with NODE_ENV=${env.NODE_ENV ?? '(unset)'}; set NODE_ENV=development to run ${requested}\n`
  );
  return undefined;
}

/** This platform's package, fetched from the registry at `version`. */
async function downloadNativeBin(
  suffix: string,
  version: string,
  env: NodeJS.ProcessEnv,
  timeoutMs?: number
): Promise<string> {
  const [fetcher, { getOctocodeHome }] = await Promise.all([
    import('../../../octocode-native/bin/fetch-binary.cjs'),
    import('./native-config.js'),
  ]);
  return fetcher.fetchNativeBinary({
    suffix,
    version,
    home: getOctocodeHome(env),
    env,
    ...(timeoutMs !== undefined ? { timeoutMs } : {}),
  });
}

/**
 * The native binary to run: `OCTOCODE_NATIVE_BIN` in development, else the
 * installed platform package's binary, else (given `nativeVersion`) the
 * platform package fetched from the registry. Never throws.
 */
export async function resolveNativeBin(
  env: NodeJS.ProcessEnv = process.env,
  nativeVersion: string | undefined = bundledNativeVersion,
  options?: ResolveNativeOptions
): Promise<NativeBin> {
  // The common call sets no override: it skips the config import and its microtask hops.
  const requested = env.OCTOCODE_NATIVE_BIN?.trim();
  const explicit = requested ? await devOverride(requested, env) : undefined;
  if (explicit) {
    const stat = statSync(explicit, { throwIfNoEntry: false });
    if (!stat) {
      return {
        error: `OCTOCODE_NATIVE_BIN points at a missing path: ${explicit}`,
      };
    }
    if (!stat.isFile()) {
      return {
        error: `OCTOCODE_NATIVE_BIN does not point at a regular file: ${explicit}`,
      };
    }
    return { bin: explicit };
  }
  try {
    return { bin: resolver.resolveNativeBinaryPath() };
  } catch (error) {
    const suffix = missingSuffix(error);
    if (!suffix || !nativeVersion) return { error: errorMessage(error) };
    const timeoutMs =
      options?.timeoutMs ??
      (options?.argv !== undefined &&
      servesMcp(options.argv, process.stdin.isTTY)
        ? MCP_FETCH_TIMEOUT_MS
        : undefined);
    try {
      return {
        bin: await downloadNativeBin(suffix, nativeVersion, env, timeoutMs),
      };
    } catch (fetchError) {
      return {
        error: `${errorMessage(error)}\nDownloading it from the registry failed too: ${errorMessage(fetchError)}`,
      };
    }
  }
}

/**
 * Synchronously returns the co-located executable platform binary path when
 * installed alongside `@octocodeai/octocode-native`, or `undefined` when absent
 * (allowing MCP config writers and callers to bypass Node/npx wrapper overhead).
 */
export function resolveInstalledNativeBin(): string | undefined {
  try {
    return resolver.resolveNativeBinaryPath();
  } catch {
    return undefined;
  }
}

export async function delegateToNative(
  bin: string,
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): Promise<number> {
  try {
    const launcher =
      await import('../../../octocode-native/bin/launch-native.cjs');
    return await launcher.runForwardingSignals(bin, argv, { env });
  } catch (error) {
    throw new NativeLaunchError(
      `The native Octocode binary could not start (${bin}): ${errorMessage(error)}`,
      { cause: error }
    );
  }
}

function hasDirtyEnvEntry(env: NodeJS.ProcessEnv): boolean {
  for (const key in env) {
    if (!Object.prototype.hasOwnProperty.call(env, key)) continue;
    const value = env[key];
    if (
      typeof value !== 'string' ||
      key.includes('\0') ||
      value.includes('\0')
    ) {
      return true;
    }
  }
  return false;
}

function normalizeExecEnv(
  env: NodeJS.ProcessEnv
): NodeJS.ProcessEnv | Record<string, string> {
  if (!hasDirtyEnvEntry(env)) return env;
  const clean: Record<string, string> = {};
  for (const [key, value] of Object.entries(env)) {
    if (typeof value !== 'string' || key.includes('\0') || value.includes('\0'))
      continue;
    clean[key] = value;
  }
  return clean;
}

function safeExecErrorMessage(error: unknown): string {
  if (
    typeof error === 'object' &&
    error !== null &&
    'code' in error &&
    error.code === 'ERR_INVALID_ARG_VALUE'
  ) {
    return 'ERR_INVALID_ARG_VALUE';
  }
  return errorMessage(error);
}

export async function execOrDelegateToNative(
  bin: string,
  argv: readonly string[],
  env: NodeJS.ProcessEnv = process.env
): Promise<number> {
  if (process.platform !== 'win32' && typeof process.execve === 'function') {
    const cleanEnv = normalizeExecEnv(env);
    for (const stream of [process.stdin, process.stdout, process.stderr]) {
      (
        stream as { _handle?: { setBlocking?: (blocking: boolean) => void } }
      )._handle?.setBlocking?.(true);
    }
    const originalEmitWarning = process.emitWarning;
    process.emitWarning = (warning: string | Error, ...rest: unknown[]) => {
      const type =
        typeof rest[0] === 'string'
          ? rest[0]
          : (warning as { name?: string })?.name;
      if (type === 'ExperimentalWarning') return;
      Reflect.apply(originalEmitWarning, process, [warning, ...rest]);
    };
    try {
      process.execve(bin, [bin.includes('\0') ? '' : bin, ...argv], cleanEnv);
    } catch (error) {
      for (const stream of [process.stdin, process.stdout, process.stderr]) {
        if (!stream.isTTY) {
          (
            stream as {
              _handle?: { setBlocking?: (blocking: boolean) => void };
            }
          )._handle?.setBlocking?.(false);
        }
      }
      throw new NativeLaunchError(
        `The native Octocode binary could not start (${bin}): ${safeExecErrorMessage(error)}`,
        { cause: error }
      );
    } finally {
      process.emitWarning = originalEmitWarning;
    }
  }
  return delegateToNative(bin, argv, env);
}
