/**
 * The Octocode home directory on every platform: `OCTOCODE_HOME` when set,
 * else `<os.homedir()>/.octocode`.
 */
import { homedir } from 'node:os';
import path from 'node:path';

function osHome(env: Record<string, string | undefined>): string {
  const fromHome = env['HOME']?.trim();
  if (fromHome) return fromHome;
  const fromProfile = env['USERPROFILE']?.trim();
  if (fromProfile) return fromProfile;
  return homedir();
}

export function getOctocodeHome(
  env: Record<string, string | undefined> = process.env
): string {
  const base = osHome(env);
  const override = env['OCTOCODE_HOME']?.trim();
  if (override) {
    if (override === '~') return path.resolve(base);
    if (override.startsWith('~/') || override.startsWith('~\\')) {
      return path.resolve(path.join(base, override.slice(2)));
    }
    return path.resolve(override);
  }
  return path.join(base, '.octocode');
}
