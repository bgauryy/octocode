import {
  bundledNativeVersion,
  execOrDelegateToNative,
  NativeLaunchError,
  resolveInstalledNativeBin,
  resolveNativeBin,
} from './native-delegate.js';

export function runCLI(
  argv: readonly string[] = process.argv.slice(2)
): Promise<void> {
  if (!process.env.OCTOCODE_NATIVE_BIN?.trim()) {
    const installed = resolveInstalledNativeBin();
    if (installed) {
      return execOrDelegateToNative(installed, argv).then(code => {
        process.exitCode = code;
      });
    }
  }
  return resolveNativeBin(process.env, bundledNativeVersion, { argv }).then(
    resolved => {
      if ('error' in resolved) throw new NativeLaunchError(resolved.error);
      return execOrDelegateToNative(resolved.bin, argv).then(code => {
        process.exitCode = code;
      });
    }
  );
}
