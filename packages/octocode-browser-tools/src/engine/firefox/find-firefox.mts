// Where Firefox lives: OCTOCODE_FIREFOX_PATH, then the standard install locations of this OS.
import { existsSync, readdirSync, realpathSync } from 'node:fs';
import { delimiter, join } from 'node:path';
import { platform } from 'node:os';

export const FIREFOX_PATH_ENV = 'OCTOCODE_FIREFOX_PATH';

function macCandidates(): string[] {
  const out: string[] = [];
  for (const dir of [
    '/Applications',
    join(process.env.HOME ?? '', 'Applications'),
  ]) {
    let names: string[] = [];
    try {
      names = readdirSync(dir);
    } catch {
      continue;
    }
    for (const name of names.toSorted())
      if (/^Firefox.*\.app$/.test(name))
        out.push(join(dir, name, 'Contents', 'MacOS', 'firefox'));
  }
  return out;
}

function onPath(name: string): string | undefined {
  for (const dir of (process.env.PATH ?? '').split(delimiter)) {
    const file = join(dir, name);
    if (dir && existsSync(file)) return file;
  }
  return undefined;
}

function windowsCandidates(): string[] {
  return [
    process.env.PROGRAMFILES,
    process.env['PROGRAMFILES(X86)'],
    process.env.LOCALAPPDATA,
  ]
    .filter((dir): dir is string => Boolean(dir))
    .map(dir => join(dir, 'Mozilla Firefox', 'firefox.exe'));
}

export const firefoxNotFoundMessage = () =>
  `Firefox not found. Set ${FIREFOX_PATH_ENV} to the firefox executable, or install Firefox in a standard location (macOS /Applications/Firefox*.app, Linux firefox on PATH, Windows Program Files\\Mozilla Firefox).`;

/** The Firefox executable, or an error naming every place that was checked. */
export function findFirefox(): string {
  const configured = process.env[FIREFOX_PATH_ENV]?.trim();
  if (configured) {
    // macOS Firefox locates XPCOM from its launch path and can fail on '..'.
    // Preserve launcher names elsewhere, including Linux Snap symlinks.
    if (existsSync(configured))
      return platform() === 'darwin'
        ? realpathSync.native(configured)
        : configured;
    throw new Error(
      `${FIREFOX_PATH_ENV}=${configured} does not exist. ${firefoxNotFoundMessage()}`
    );
  }
  const os = platform();
  const found =
    os === 'darwin'
      ? macCandidates().find(file => existsSync(file))
      : os === 'win32'
        ? windowsCandidates().find(file => existsSync(file))
        : (onPath('firefox') ?? onPath('firefox-esr'));
  if (!found) throw new Error(firefoxNotFoundMessage());
  return found;
}

/** Like findFirefox, but undefined instead of an error (test skip checks). */
export function tryFindFirefox(): string | undefined {
  try {
    return findFirefox();
  } catch {
    return undefined;
  }
}
