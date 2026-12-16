import {
  bundledNativeVersion,
  delegateToNative,
  NativeLaunchError,
  resolveNativeBin,
} from './native-delegate.js';

export async function runCLI(
  argv: readonly string[] = process.argv.slice(2)
): Promise<void> {
  const resolved = await resolveNativeBin(process.env, bundledNativeVersion, {
    argv,
  });
  if ('error' in resolved) throw new NativeLaunchError(resolved.error);
  process.exitCode = await delegateToNative(resolved.bin, argv);
}
