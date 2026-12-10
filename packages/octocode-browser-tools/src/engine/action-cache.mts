// Remembered locators for `act` steps: <workspace>/.octocode/octocode-browser-tools/action-cache.json maps
// page origin + label to a stable selector, role, accessible name and tag of the element a step used.
// Only locator facts are stored: never a typed value or other page content.
import { randomUUID } from 'node:crypto';
import {
  chmodSync,
  existsSync,
  realpathSync,
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { PACKAGE_TMP, octocodeWorkspace } from './engine-io.mjs';

const PACKAGE_DIR = PACKAGE_TMP.slice(0, 1);

/** What is remembered about the element a labelled step used. */
export type CacheEntry = {
  selector: string;
  role: string;
  name: string;
  tag: string;
  updatedAt: string;
};

export type CacheStore = {
  version: 1;
  origins: Record<string, Record<string, CacheEntry>>;
};

export const CACHE_LABEL_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
export const MAX_ENTRIES_PER_ORIGIN = 64;
export const MAX_ENTRIES_TOTAL = 512;
const MAX_FIELD_CHARS = 300;

/** The remembered-locator file, in the package's own folder under the workspace `.octocode`. */
export const actionCachePath = (octocodeDir = octocodeWorkspace()) =>
  join(octocodeDir, ...PACKAGE_DIR, 'action-cache.json');

/** A per-write temp file (under `tmp/` when sandboxed, else beside `file`) so concurrent writers never collide. */
function uniqueTempPath(file: string) {
  const siblingTmp = join(dirname(file), 'tmp');
  if (existsSync(siblingTmp))
    return join(siblingTmp, `action-cache-${process.pid}-${randomUUID()}.tmp`);
  return `${file}.${process.pid}.${randomUUID()}.tmp`;
}

/** The exact target paths a sandboxed engine may rename onto (temp writes go inside the already-writable `tmp/` dir). */
export function actionCacheWritePaths(octocodeDir = octocodeWorkspace()) {
  const file = actionCachePath(octocodeDir);
  const real = join(realpathOrSelf(dirname(file)), basename(file));
  return [...new Set([file, real])];
}

function realpathOrSelf(path: string) {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

export const isCacheLabel = (label: unknown): label is string =>
  typeof label === 'string' && CACHE_LABEL_PATTERN.test(label);

const text = (value: unknown) =>
  typeof value === 'string' && value.length <= MAX_FIELD_CHARS ? value : null;

function readEntry(value: unknown): CacheEntry | null {
  if (!value || typeof value !== 'object') return null;
  const e = value as Record<string, unknown>;
  const [selector, role, name, tag] = [e.selector, e.role, e.name, e.tag].map(
    text
  );
  if (
    selector === null ||
    role === null ||
    name === null ||
    tag === null ||
    typeof e.updatedAt !== 'string' ||
    Number.isNaN(Date.parse(e.updatedAt))
  )
    return null;
  return { selector, role, name, tag, updatedAt: e.updatedAt };
}

const emptyStore = (): CacheStore => ({
  version: 1,
  origins: Object.create(null),
});

/** The stored map; a missing file is empty, and malformed content is dropped (the cache only holds derived hints). */
export function loadStore(
  file: string,
  warn: (message: string) => void = () => {}
): CacheStore {
  const store = emptyStore();
  let raw: string;
  try {
    raw = readFileSync(file, 'utf8');
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT')
      warn(
        `action cache unreadable (${(error as Error).message}); ignoring it`
      );
    return store;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    warn('action cache is not valid JSON; ignoring it');
    return store;
  }
  const origins = (parsed as { origins?: unknown } | null)?.origins;
  if (!origins || typeof origins !== 'object') return store;
  for (const [origin, labels] of Object.entries(origins)) {
    if (!labels || typeof labels !== 'object') continue;
    for (const [label, value] of Object.entries(labels)) {
      const entry = isCacheLabel(label) ? readEntry(value) : null;
      if (entry) (store.origins[origin] ??= Object.create(null))[label] = entry;
    }
  }
  return store;
}

export function readCacheEntry(
  file: string,
  origin: string,
  label: string,
  warn?: (message: string) => void
): CacheEntry | null {
  return loadStore(file, warn).origins[origin]?.[label] ?? null;
}

type Row = [string, CacheEntry];
const oldestFirst = (a: Row, b: Row) =>
  Date.parse(a[1].updatedAt) - Date.parse(b[1].updatedAt);

/** Drops the least recently updated entries until each origin and the whole store fit their caps. */
export function evict(
  store: CacheStore,
  perOrigin = MAX_ENTRIES_PER_ORIGIN,
  total = MAX_ENTRIES_TOTAL
) {
  for (const labels of Object.values(store.origins)) {
    const rows = Object.entries(labels).sort(oldestFirst);
    for (const [label] of rows.slice(0, Math.max(0, rows.length - perOrigin)))
      delete labels[label];
  }
  const all = Object.entries(store.origins).flatMap(([origin, labels]) =>
    Object.entries(labels).map(
      ([label, entry]): [string, string, CacheEntry] => [origin, label, entry]
    )
  );
  const byAge = [...all].sort((a, b) =>
    oldestFirst([a[1], a[2]], [b[1], b[2]])
  );
  for (const [origin, label] of byAge.slice(0, Math.max(0, all.length - total)))
    delete store.origins[origin][label];
  for (const [origin, labels] of Object.entries(store.origins))
    if (!Object.keys(labels).length) delete store.origins[origin];
}

/** Writes through a unique temp file and a rename, so concurrent writers never collide and readers never see half a file. */
export function saveStore(file: string, store: CacheStore) {
  const dir = dirname(file);
  // The package folder normally exists; a sandboxed engine may not touch it, so create it only when missing.
  if (!existsSync(dir)) mkdirSync(dir, { recursive: true, mode: 0o700 });
  const temp = uniqueTempPath(file);
  try {
    writeFileSync(temp, `${JSON.stringify(store, null, 2)}\n`, {
      mode: 0o600,
      flag: 'wx',
    });
    chmodSync(temp, 0o600);
    renameSync(temp, file);
  } catch (error) {
    rmSync(temp, { force: true });
    throw error;
  }
}

/** Remembers `entry` for origin + label, evicting the least recently used entries past the caps. */
export function writeCacheEntry(
  file: string,
  origin: string,
  label: string,
  entry: Omit<CacheEntry, 'updatedAt'>,
  now = new Date(),
  caps: { perOrigin?: number; total?: number } = {},
  warn?: (message: string) => void
) {
  if (!CACHE_LABEL_PATTERN.test(label))
    throw new Error(`Invalid cache label: ${JSON.stringify(label)}`);
  const store = loadStore(file, warn);
  (store.origins[origin] ??= Object.create(null))[label] = {
    selector: entry.selector,
    role: entry.role,
    name: entry.name,
    tag: entry.tag,
    updatedAt: now.toISOString(),
  };
  evict(store, caps.perOrigin, caps.total);
  saveStore(file, store);
}

/**
 * Page-side source of `(element, count, escape) => string`: the most stable selector that matches only
 * `element` (`count(selector)` is how many elements a selector matches, `escape` is CSS.escape), or ''
 * when none is unique. Prefers #id, data-testid/data-test/data-qa, [name], [aria-label], then a short
 * structural path from the nearest uniquely identifiable ancestor.
 */
export const CHOOSE_SELECTOR_SOURCE = `(el, count, escape) => {
  const quote = v => '"' + String(v).replace(/[\\\\"]/g, '\\\\$&') + '"';
  const only = s => count(s) === 1;
  const tag = el.localName;
  if (el.id && only('#' + escape(el.id))) return '#' + escape(el.id);
  for (const attr of ['data-testid', 'data-test', 'data-qa']) {
    const v = el.getAttribute(attr);
    if (v && only('[' + attr + '=' + quote(v) + ']')) return '[' + attr + '=' + quote(v) + ']';
  }
  for (const attr of ['name', 'aria-label']) {
    const v = el.getAttribute(attr);
    if (!v) continue;
    const bare = '[' + attr + '=' + quote(v) + ']';
    if (only(bare)) return bare;
    if (only(tag + bare)) return tag + bare;
  }
  const step = node => {
    const parent = node.parentElement;
    const same = parent ? [...parent.children].filter(c => c.localName === node.localName) : [node];
    return same.length === 1 ? node.localName : node.localName + ':nth-of-type(' + (same.indexOf(node) + 1) + ')';
  };
  const parts = [];
  for (let node = el; node && node.nodeType === 1; node = node.parentElement) {
    if (node !== el && node.id && only('#' + escape(node.id))) {
      parts.unshift('#' + escape(node.id));
      const path = parts.join(' > ');
      return only(path) ? path : '';
    }
    parts.unshift(step(node));
    if (node.localName === 'html') break;
    const path = parts.join(' > ');
    if (parts.length > 1 && only(path)) return path;
  }
  const full = parts.join(' > ');
  return only(full) ? full : '';
}`;

/** Joins the selectors of an element's nested open shadow roots, outermost host first. */
export const SHADOW_COMBINATOR = ' >>> ';

/**
 * The page function describing the element it is called on: selector and tag. An element in open
 * shadow roots gets one selector per root joined by ' >>> ' (host selector first); '' in a closed
 * shadow root or a child frame.
 */
export const DESCRIBE_ELEMENT_FN = `function() {
  const choose = ${CHOOSE_SELECTOR_SOURCE};
  const doc = this.ownerDocument;
  const segments = [];
  if (!doc.defaultView.frameElement) {
    let el = this;
    for (;;) {
      const root = el.getRootNode();
      const count = s => { try { return root.querySelectorAll(s).length; } catch { return 0; } };
      const segment = choose(el, count, CSS.escape);
      if (!segment) { segments.length = 0; break; }
      segments.unshift(segment);
      if (root === doc) break;
      if (!(root instanceof ShadowRoot) || root.host.shadowRoot !== root) { segments.length = 0; break; }
      el = root.host;
    }
  }
  return { selector: segments.join(${JSON.stringify(SHADOW_COMBINATOR)}), tag: this.localName };
}`;
