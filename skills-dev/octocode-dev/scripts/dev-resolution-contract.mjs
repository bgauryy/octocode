import { createRequire } from 'node:module';

const { PLATFORMS, platformPackageName } = createRequire(import.meta.url)(
  '../../../packages/octocode-native/bin/platform.cjs'
);

export function managedResolutionPackages() {
  return [
    '@octocodeai/config',
    '@octocodeai/octocode-core',
    '@octocodeai/agent-testing',
    ...Object.keys(PLATFORMS).map(platformPackageName),
  ];
}

export function isLocalResolution(spec) {
  return (
    typeof spec === 'string' && /^(?:workspace:|file:|link:|portal:)/.test(spec)
  );
}

export const CORE = '@octocodeai/octocode-core';

/** `resolutions` with the core resolved to `spec`, or no longer linked when `spec` is null; the rest as written. */
export function withCore(resolutions, spec) {
  const next = { ...resolutions };
  if (spec) next[CORE] = spec;
  else if (isLocalResolution(next[CORE])) delete next[CORE];
  return next;
}
