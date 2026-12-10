// Where safaridriver lives: OCTOCODE_SAFARIDRIVER_PATH (any OS, so a stand-in WebDriver server works anywhere), then
// the macOS system locations.
import { existsSync } from 'node:fs';
import { platform } from 'node:os';

export const SAFARIDRIVER_PATH_ENV = 'OCTOCODE_SAFARIDRIVER_PATH';
const MAC_CANDIDATES = [
  '/usr/bin/safaridriver',
  '/System/Cryptexes/App/usr/bin/safaridriver',
];

export const safariNotFoundMessage = () =>
  `Safari WebDriver needs macOS Safari: safaridriver ships with macOS (run 'safaridriver --enable' once in Terminal, or turn on Safari > Develop > Allow Remote Automation). On another OS, or for a different driver, set ${SAFARIDRIVER_PATH_ENV} to a W3C WebDriver executable that accepts -p <port>.`;

/** The safaridriver executable, or an error naming every place that was checked. */
export function findSafariDriver(): string {
  const configured = process.env[SAFARIDRIVER_PATH_ENV]?.trim();
  if (configured) {
    if (existsSync(configured)) return configured;
    throw new Error(
      `${SAFARIDRIVER_PATH_ENV}=${configured} does not exist. ${safariNotFoundMessage()}`
    );
  }
  const found =
    platform() === 'darwin'
      ? MAC_CANDIDATES.find(file => existsSync(file))
      : undefined;
  if (!found)
    throw new Error(
      `safaridriver not found (checked ${platform() === 'darwin' ? MAC_CANDIDATES.join(', ') : 'nothing: not macOS'}). ${safariNotFoundMessage()}`
    );
  return found;
}
