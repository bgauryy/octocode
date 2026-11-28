// Freshness of staged native artifacts: each platform's `octocode-mcp` binary (CLI
// and MCP server) must embed the contract fingerprint and the release version they were
// published for. An artifact built before a contract change or a version bump
// still runs, so existence alone (check-outputs) does not catch it. A release
// also needs release builds: `build:dev` stages the host's debug build in place.
import fs from 'node:fs';
import path from 'node:path';
import { PLATFORMS, executableName, getPlatformSuffix } from '../../../packages/octocode-native/bin/platform.cjs';
import { isDebugBuild } from '../../../packages/octocode-native/scripts/stage-binary.cjs';

/** The host's staged binaries; all platforms only when explicitly requested. */
export function stagedNativeArtifacts(npmRoot, { all = false } = {}) {
  const platform = all ? null : getPlatformSuffix();
  if (!all && !platform) throw new Error(`Unsupported native host ${process.platform}-${process.arch}`);
  if (!fs.existsSync(npmRoot)) return [];
  return fs
    .readdirSync(npmRoot, { withFileTypes: true })
    .filter(entry => entry.isDirectory() && Object.hasOwn(PLATFORMS, entry.name) && (all || entry.name === platform))
    .flatMap(entry => {
      const file = path.join(npmRoot, entry.name, executableName(PLATFORMS[entry.name].os));
      return fs.existsSync(file) ? [file] : [];
    });
}

/** Artifacts that lack `fingerprint` or `version` in their bytes. */
export function staleArtifacts(artifacts, fingerprint, version) {
  return artifacts.filter(file => {
    const bytes = fs.readFileSync(file);
    return !bytes.includes(Buffer.from(fingerprint)) || !bytes.includes(Buffer.from(version));
  });
}

/** Artifacts built with the dev profile (debug builds). */
export function debugArtifacts(artifacts) {
  return artifacts.filter(file => isDebugBuild(fs.readFileSync(file)));
}
