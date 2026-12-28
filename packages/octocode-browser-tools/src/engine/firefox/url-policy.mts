// URLs a Firefox open or goto may load.
const ALLOWED = /^(?:https?:\/\/|about:blank(?:[?#].*)?$)/i;

/** A refusal for a URL other than http(s) or about:blank, else undefined. */
export function urlRefusal(url: string, where: string): string | undefined {
  return ALLOWED.test(url.trim())
    ? undefined
    : `[POLICY] ${where}: Firefox loads only http(s) and about:blank URLs (got ${url.trim().split(':')[0]}:).`;
}
